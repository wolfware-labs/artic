//! The service behind [`HotReload`](super::HotReload): the watched folder, its loader, the view
//! file of each code type, and the UI-thread side of the watcher thread.
//!
//! A code type is built by its generated `create`, which asks the service for the file that names
//! the type as its `x:Class`; only this module knows that a view is a file. The service maps each
//! code type to its file when it starts, by reading each view under the folder once, and again
//! whenever it loads a file. Like the view compiler, it doesn't follow a link to a folder, so a
//! view reached only through one isn't watched and builds compiled.
//!
//! The watcher thread holds only paths. It sends each file whose writes have stopped for
//! [`INTERVAL`] to its service, through a channel the service owns, and posts a task with
//! [`Dispatcher::post`] that only wakes the UI thread, when nothing it sent waits there yet, so a
//! burst of files wakes it once. The runner's after-drain hook calls [`reload_due`] to read the
//! channel, swap live views in place and deliver the results to the app's `on_reload`. The hook
//! then updates each window's overlay from the service active after those callbacks.
//! Stopping a service drops its channel and any pending messages. A wake posted before a
//! restart reads from the new service's channel and cannot replay an earlier save.
//! A folder created or renamed under the watched folder waits like a file. Once due, it
//! counts each view under it as written, since the watcher names only the folder. Scanning
//! then finds views written before the watcher began watching the folder. On Linux the
//! watcher reports a new folder before it starts watching it.
//! A view that still waits on writes the watcher reported for it, or for a subfolder above it, is
//! left out, and loads once they stop, so a burst of writes loads it once. When the watcher asks
//! for a rescan, since it lost events, the folder waits the same way, and every view under it
//! counts as written, so each loads again and its code type is mapped afresh; where the watcher
//! watches folder by folder ([`REWATCH_ON_RESCAN`]), the thread first sends a request to watch the
//! folder again, which the hook answers before it loads, since a subfolder made meanwhile may be
//! unwatched.

#[path = "xaml_hot_reload_overlay.rs"]
mod overlay;

use super::Reload;
use crate::view::{Diagnostics, LoadedView, RegistryError, SourceId, SourceMap, TypeInfo};
use crate::xaml::{Limits, Loader, NamespaceMap};
use artic_core::dispatcher::Dispatcher;
use artic_core::error::Chain;
use artic_core::tree::{Handle, NodeId, UiTree};
use artic_diagnostics::escape_for_display;
use artic_element::ElementKind;
use artic_platform::Runner;
use artic_registry::UiType;
use artic_render::Renderer;
use artic_view_loader::UnknownCodeType;
use artic_xaml_lang::Xaml;
use notify::event::{ModifyKind, RenameMode};
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryIter};
use std::time::{Duration, Instant};
use std::{fs, thread};

/// Whether a rescan watches the folder again: on Linux and Android, whose watcher (inotify) watches
/// each folder on its own and adds a subfolder only when it reports it made, so one made while it
/// lost events stays unwatched. Elsewhere the watcher covers the whole tree, and watching again
/// gains nothing: on macOS it restarts the watcher's stream, which drops the events in between.
const REWATCH_ON_RESCAN: bool = cfg!(any(target_os = "linux", target_os = "android"));

/// How long a view file must go unwritten before it loads again: editors write a file several
/// times in one save, and each burst of writes loads it once.
pub const INTERVAL: Duration = Duration::from_millis(100);

/// The id of the next service, which tells it from the one it replaces.
static NEXT_SERVICE: AtomicU64 = AtomicU64::new(0);

type OnReload = Box<dyn FnMut(&mut UiTree, Reload)>;

thread_local! {
    /// The UI thread's service, from the last [`start_service`].
    static SERVICE: RefCell<Option<Service>> = const { RefCell::new(None) };
    /// Whether [`start_service`] ran on the UI thread since a runner last registered there, or
    /// since a runner's after-drain hook last ran: the app being built started hot reload.
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

/// Escapes nonprinting characters in a path for a log line.
fn shown(path: &Path) -> Cow<'_, str> {
    match path.to_string_lossy() {
        Cow::Borrowed(text) => escape_for_display(text),
        Cow::Owned(text) => Cow::Owned(escape_for_display(&text).into_owned()),
    }
}

/// Puts the service watching `dir` on the current thread, in place of the last one, or none when
/// there's no `dir` or the service can't be made, logging why.
pub(super) fn start_service(namespaces: NamespaceMap, dir: Option<&Path>, on_reload: OnReload) {
    let service = match dir {
        Some(dir) => match Service::new(namespaces, dir, on_reload) {
            Ok(service) => Some(service),
            Err(error) => {
                log::warn!(
                    "view hot reload is off for {}: {}",
                    shown(dir),
                    Chain(&error)
                );
                None
            }
        },
        None => {
            log::debug!(
                "view hot reload is off: this is a release build, or no views folder was compiled"
            );
            None
        }
    };
    SERVICE.with(|current| current.replace(service));
    STARTED.set(true);
}

/// Starts the service as [`HotReload::start`](super::HotReload::start) does: on no folder in a
/// build without debug assertions.
pub(super) fn start(
    namespaces: NamespaceMap,
    dir: Option<&Path>,
    on_reload: impl FnMut(&mut UiTree, Reload) + 'static,
) {
    start_service(
        namespaces,
        dir.filter(|_| cfg!(debug_assertions)),
        Box::new(on_reload),
    );
}

/// Registers an after-drain hook that calls [`reload_due`] and then updates the overlays.
///
/// The runner takes ownership if hot reload started in the app's build closure or before
/// `run` outside any app. Dropping that runner stops the current service, even if a callback
/// replaced the original one. Otherwise the runner owns no service. Each hook invocation
/// clears the start record so the next runner never takes over a start from this app.
pub(crate) fn register<R: Renderer>(runner: &mut Runner<R>, build: BuildGuard) {
    let owner = build.into_owner();
    let application = runner.application();
    let mut overlay = overlay::Overlay::default();
    runner.hooks().after_drain(move |tree| {
        let _ = &owner;
        reload_due(tree);
        let revision = SERVICE.with_borrow(|service| {
            service
                .as_ref()
                .map(|s| overlay::Revision::new(s.id, s.revision))
        });
        overlay.sync(tree, application, revision, || {
            SERVICE.with_borrow(|service| {
                service
                    .as_ref()
                    .map_or_else(String::new, |s| s.overlay_lines().join("\n"))
            })
        });
        STARTED.set(false);
    });
}

/// Hot reload's hold while an app builds, before its runner exists, taken before the build closure
/// runs. [`register`] hands it to the runner; dropped before that, as when the build closure starts
/// hot reload and then panics, it ends the service the runner would have held and clears the
/// record of the start, so the next app on the thread doesn't take that service over.
#[must_use = "the service started while the app builds ends when this drops"]
pub(crate) struct BuildGuard(());

impl BuildGuard {
    /// Takes the hold before an app's build closure runs.
    pub(crate) fn new() -> BuildGuard {
        BuildGuard(())
    }

    /// The runner's hold: an owner when hot reload was started since the last registration, which
    /// clears the record of the start, so this guard's own drop then ends nothing.
    fn into_owner(self) -> Option<Owner> {
        take_start()
    }
}

impl Drop for BuildGuard {
    fn drop(&mut self) {
        drop(take_start());
    }
}

/// An owner of the service when hot reload was started since the last registration, clearing the
/// record of the start.
fn take_start() -> Option<Owner> {
    if STARTED.replace(false) {
        Some(Owner)
    } else {
        None
    }
}

/// A runner's hold on the thread's hot reload: dropping it ends the current service. One app runs
/// at a time, since `run` refuses an app while another's runner lives, so no other runner on the
/// thread holds the service meanwhile.
struct Owner;

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = SERVICE.try_with(|service| service.try_borrow_mut().ok()?.take());
    }
}

/// Why hot reload can't start on a folder: which step failed, with its cause.
#[derive(Debug, thiserror::Error)]
enum StartError {
    /// The registry of the linked types has duplicates.
    #[error("the view loader can't be made")]
    Loader(#[from] RegistryError),
    /// The OS can't watch the folder, as when it doesn't exist.
    #[error("the folder can't be watched")]
    Watch(#[from] notify::Error),
    /// The thread that debounces the watcher's events can't be spawned.
    #[error("the watcher thread can't start")]
    Thread(#[source] std::io::Error),
}

/// What a watcher thread sends its service: a view due, or a request to watch the folder again.
enum Change {
    Due(PathBuf),
    Rescan,
}

/// A watcher thread's way to its service: the sending side of the service's channel, and whether a
/// wake is posted that the UI thread hasn't answered yet, which the service shares.
#[derive(Clone)]
struct Outbox {
    sender: Sender<Change>,
    waiting: Arc<AtomicBool>,
}

impl Outbox {
    /// Sends `file`, a due view, as the watcher reported it.
    fn due(&self, file: PathBuf) {
        self.send(Change::Due(file));
    }

    /// Asks the service to watch its folder again after a rescan, on Linux and Android
    /// ([`REWATCH_ON_RESCAN`]); elsewhere it sends nothing.
    fn rescan(&self) {
        if REWATCH_ON_RESCAN {
            self.send(Change::Rescan);
        }
    }

    /// Sends `change`, and posts [`wake`] when no wake waits for the UI thread. A service that
    /// stopped gets nothing, and no wake is posted for it.
    fn send(&self, change: Change) {
        if self.sender.send(change).is_ok() && !self.waiting.swap(true, Ordering::AcqRel) {
            Dispatcher::post(wake);
        }
    }
}

/// Wakes the UI thread so [`reload_due`] can read the current service's channel after the drain.
fn wake() {}

/// A service's side of the channel its watcher thread sends on, with the [`Outbox`] it hands the
/// thread.
struct Inbox {
    outbox: Outbox,
    changes: Receiver<Change>,
}

impl Inbox {
    /// An empty channel, with no wake waiting.
    fn new() -> Inbox {
        let (sender, changes) = mpsc::channel();
        let waiting = Arc::new(AtomicBool::new(false));
        Inbox {
            outbox: Outbox { sender, waiting },
            changes,
        }
    }

    /// What the thread sent since the last call, in order. The wake is answered first, so a change
    /// sent while these are taken posts another.
    fn take(&self) -> TryIter<'_, Change> {
        self.outbox.waiting.swap(false, Ordering::AcqRel);
        self.changes.try_iter()
    }
}

/// The loader's error limit and the overlay's budget for problems in one report.
const MAX_LINES: usize = 20;

/// How many other failing files get a headline below the full report.
const MAX_OTHER_FILES: usize = 4;

/// A failed save outranks a failed create. Within each group the highest revision wins.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum FailureOrder {
    Created(u64),
    Saved(u64),
}

/// One file's current report, ordered by its last failed save or its first failed create.
#[derive(Debug)]
struct Failure {
    headlines: Vec<String>,
    seq: FailureOrder,
}

/// The UI thread's hot reload: its id, the watched folder, its loader, the view file of each code
/// type, the roots of the views `create` built while it ran, by code type, the last reload
/// failures by file and their revision, the files due, what its watcher thread sent, the app's
/// `on_reload` (none while it's lent out) and the reports made meanwhile, and the watcher, which
/// a rescan watches the folder with again, and whose drop ends its thread.
struct Service {
    id: u64,
    dir: PathBuf,
    loader: Loader,
    code_types: CodeTypes,
    views: HashMap<&'static str, Vec<NodeId>>,
    failures: BTreeMap<PathBuf, Failure>,
    revision: u64,
    due: Vec<PathBuf>,
    inbox: Inbox,
    on_reload: Option<OnReload>,
    pending: VecDeque<Reload>,
    watcher: RecommendedWatcher,
}

impl Service {
    /// The service watching `dir` by its resolved path, as the watcher reports it, and following no
    /// link to a folder under it, with the view file of each code type the files under it name, or
    /// the reason it can't: the loader, the watcher or its thread can't be made. It watches before
    /// it reads the files, so a save made while it reads them reloads once the service runs.
    fn new(
        namespaces: NamespaceMap,
        dir: &Path,
        on_reload: OnReload,
    ) -> Result<Service, StartError> {
        let dir = canonical(dir);
        let loader = Loader::for_hot_reload(namespaces)?
            .with_limits(Limits::default().with_max_errors(MAX_LINES));
        let (sender, events) = mpsc::channel();
        let mut watcher =
            RecommendedWatcher::new(sender, Config::default().with_follow_symlinks(false))?;
        watcher.watch(&dir, RecursiveMode::Recursive)?;
        let inbox = Inbox::new();
        let outbox = inbox.outbox.clone();
        let watched = dir.clone();
        thread::Builder::new()
            .name("artic-hot-reload".to_owned())
            .spawn(move || {
                watch(
                    &watched,
                    &events,
                    |file| outbox.due(file),
                    || outbox.rescan(),
                );
            })
            .map_err(StartError::Thread)?;
        let mut code_types = CodeTypes::default();
        for file in find_views(&dir) {
            let mut sources = SourceMap::new();
            if let Ok(source) = loader.read_file(&mut sources, &file) {
                code_types.map(&file, loader.check(&sources, source).code_type());
            }
        }
        log::debug!("watching views in {}", shown(&dir));
        Ok(Service {
            id: NEXT_SERVICE.fetch_add(1, Ordering::Relaxed),
            dir,
            loader,
            code_types,
            views: HashMap::new(),
            failures: BTreeMap::new(),
            revision: 0,
            due: Vec::new(),
            inbox,
            on_reload: Some(on_reload),
            pending: VecDeque::new(),
            watcher,
        })
    }

    /// Records the result before the reload goes to the app, even while its callback is lent out.
    fn note(
        &mut self,
        file: &Path,
        sources: &SourceMap,
        problems: Option<&Diagnostics>,
        seq: FailureOrder,
    ) {
        let Some(problems) = problems else {
            self.clear(file);
            return;
        };
        let failure = self.failures.entry(canonical(file)).or_insert(Failure {
            headlines: Vec::new(),
            seq,
        });
        if matches!(seq, FailureOrder::Saved(_)) {
            failure.seq = seq;
        }
        failure.headlines.clear();
        failure.headlines.extend(
            problems
                .iter()
                .map(|diagnostic| diagnostic.headline(sources)),
        );
        self.revision += 1;
    }

    fn clear(&mut self, file: &Path) {
        if !self.failures.is_empty() && self.failures.remove(&canonical(file)).is_some() {
            self.revision += 1;
        }
    }

    /// Shows the last failed save in full, falling back to a create if no saved file failed.
    fn overlay_lines(&self) -> Vec<String> {
        let Some(latest) = self.failures.values().max_by_key(|failure| failure.seq) else {
            return Vec::new();
        };
        let mut lines = latest.headlines.clone();
        lines.extend(
            self.failures
                .values()
                .filter(|failure| failure.seq != latest.seq)
                .take(MAX_OTHER_FILES)
                .filter_map(|failure| failure.headlines.first().cloned()),
        );
        match self.failures.len().saturating_sub(1 + MAX_OTHER_FILES) {
            0 => {}
            1 => lines.push("and 1 more file with problems".to_owned()),
            more => lines.push(format!("and {more} more files with problems")),
        }
        lines
    }

    /// Loads `file`, a view's path under the folder, into `tree` as the code type at `expected`,
    /// which the caller is building, maps its declared code type to the file and logs the result.
    fn load(&mut self, tree: &mut UiTree, file: PathBuf, expected: &'static TypeInfo) -> Loaded {
        let started = Instant::now();
        let mut sources = SourceMap::new();
        let result = self
            .loader
            .read_file(&mut sources, &file)
            .and_then(|source| {
                let checked = self.loader.check(&sources, source);
                self.code_types.map(&file, checked.code_type());
                checked.build(tree, Some(expected))
            });
        log_load(&file, result.as_ref().map(|_| ()), started);
        self.note(
            &file,
            &sources,
            result.as_ref().err(),
            FailureOrder::Created(self.revision),
        );
        match result {
            Ok(view) => Loaded::View(view),
            Err(problems) => Loaded::Failed(Reload {
                file,
                sources,
                result: Err(problems),
            }),
        }
    }

    /// Loads `file`, a view's path under the folder that changed, maps the code type it names to
    /// it, and swaps in `tree` every live view of that code type `create` built while the service
    /// ran, when `file` is the one file that names the type, logging how it went. If the file
    /// names no code type, shares its type with another file, or has no live view of its type,
    /// the service builds it to find its problems and frees the root. The loader skips any
    /// view that swapping another view of its type frees with that view's content. One loader
    /// call checks the file and every view it swaps before the first swap and supplies the
    /// whole report on failure. On success the service logs at debug level each view it
    /// passed to the loader that didn't come back.
    fn swap(&mut self, tree: &mut UiTree, file: PathBuf) -> Reload {
        let started = Instant::now();
        let mut sources = SourceMap::new();
        let result = self
            .loader
            .read_file(&mut sources, &file)
            .and_then(|source| self.swap_views(tree, &sources, source, &file));
        log_load(&file, result.as_ref(), started);
        self.note(
            &file,
            &sources,
            result.as_ref().err(),
            FailureOrder::Saved(self.revision),
        );
        Reload {
            file,
            sources,
            result,
        }
    }

    /// Swaps the views of the code type the view `source` of `sources`, read from `file`, names,
    /// as [`swap`](Service::swap) says. Returns the roots swapped or the loader's report of up
    /// to 20 problems with the file (hot reload's `max_errors`) and a summary of any others.
    /// If a live view fails its check, its reason follows the report, for at most 22 entries.
    fn swap_views(
        &mut self,
        tree: &mut UiTree,
        sources: &SourceMap,
        source: SourceId,
        file: &Path,
    ) -> Result<Vec<NodeId>, Diagnostics> {
        let checked = self.loader.check(sources, source);
        let read = checked.code_type();
        self.code_types.map(file, read);
        let only_file = read.ok().flatten().filter(|info| {
            self.code_types
                .file_of(info.rust_path)
                .is_some_and(|only| canonical(&only) == canonical(file))
        });
        if let Some(info) = only_file {
            let views = live_views(&mut self.views, tree, info).clone();
            if !views.is_empty() {
                let roots: Vec<_> = checked
                    .build_into(tree, &views, info)?
                    .into_iter()
                    .map(|view| view.root)
                    .collect();
                let skipped = views.len() - roots.len();
                for _ in 0..skipped {
                    log::debug!(
                        "skipped a view of `{}` that the swap of {} frees with \
                         another view's content",
                        info.rust_path,
                        shown(file)
                    );
                }
                return Ok(roots);
            }
        }
        build_and_free(checked, tree)?;
        Ok(Vec::new())
    }

    /// Records the root of a view of type `info` built in `tree`. An id from another tree that
    /// names a view of the same type here counts as that view, which is recorded once. An id that
    /// is missing or names another type is dropped, so it cannot cause a reload to fail.
    fn record(&mut self, tree: &UiTree, info: &'static TypeInfo, view: NodeId) {
        let live = live_views(&mut self.views, tree, info);
        if !live.contains(&view) {
            live.push(view);
        }
    }

    /// Takes what the watcher thread sent: each due view under the folder into `due`, by the path
    /// reported, and, on a rescan, watches the folder again. A path outside the folder isn't kept.
    fn receive(&mut self) {
        for change in self.inbox.take() {
            match change {
                Change::Due(file) if file.starts_with(&self.dir) => self.due.push(file),
                Change::Due(_) => {}
                Change::Rescan => rewatch(&mut self.watcher, &self.dir),
            }
        }
    }
}

/// What [`Service::load`] built for `create`: the view, or the failed load to hand to `on_reload`.
enum Loaded {
    View(LoadedView),
    Failed(Reload),
}

/// Logs the load time for `file` at debug level and the diagnostic count if the load failed.
fn log_load<T>(file: &Path, result: Result<T, &Diagnostics>, started: Instant) {
    match result {
        Ok(_) => log::debug!("loaded {} in {:?}", shown(file), started.elapsed()),
        Err(diagnostics) => {
            let count = diagnostics.len();
            let noun = if count == 1 {
                "diagnostic"
            } else {
                "diagnostics"
            };
            log::debug!(
                "{} has {count} {noun}, found in {:?}",
                shown(file),
                started.elapsed()
            );
        }
    }
}

/// Builds the file for its diagnostics and frees the temporary view when it succeeds.
fn build_and_free(
    checked: artic_view_loader::Checked<'_>,
    tree: &mut UiTree,
) -> Result<(), Diagnostics> {
    let view = checked.build_as_declared(tree)?;
    tree.free(view.root);
    Ok(())
}

/// Keeps only the recorded ids that name a view of the code type `info` in `tree`.
fn live_views<'v>(
    views: &'v mut HashMap<&'static str, Vec<NodeId>>,
    tree: &UiTree,
    info: &'static TypeInfo,
) -> &'v mut Vec<NodeId> {
    let live = views.entry(info.rust_path).or_default();
    live.retain(|view| tree.get(*view).is_some_and(info.is));
    live
}

/// Watches `dir` again with `watcher`, as a rescan asks on Linux and Android: their watcher watches
/// a subfolder once it reports the subfolder made, so one made while it lost events isn't watched
/// until the folder is watched again, which watches every subfolder under it. A failure is logged
/// as a warning, since changes may be missed.
fn rewatch(watcher: &mut RecommendedWatcher, dir: &Path) {
    if let Err(error) = watcher.watch(dir, RecursiveMode::Recursive) {
        log::warn!(
            "view hot reload may miss changes in {}: the folder can't be watched again: {}",
            shown(dir),
            Chain(&error)
        );
    }
}

/// The view files of each code type: the files whose `x:Class` names it, each under every path in
/// the watched folder the scan or the watcher found it at. Two paths of one file, through a link,
/// are one file.
#[derive(Debug, Default)]
struct CodeTypes {
    files: HashMap<&'static str, Vec<ViewFile>>,
}

/// A view file in the map: its path with its links resolved when it was last read, so telling two
/// paths of one file apart takes no file system call, and the paths under the watched folder it was
/// found at, in the order found: never none, since a file with no path left is dropped.
#[derive(Debug)]
struct ViewFile {
    resolved: PathBuf,
    paths: Vec<PathBuf>,
}

impl ViewFile {
    /// Adds `path` to its paths, unless it's one of them.
    fn add(&mut self, path: &Path) {
        if !self.paths.iter().any(|known| known == path) {
            self.paths.push(path.to_path_buf());
        }
    }

    /// The first of its paths that is still a file, the one it's loaded from, if any is: with none,
    /// the view was removed.
    fn present(&self) -> Option<&PathBuf> {
        self.paths.iter().find(|path| path.is_file())
    }
}

impl CodeTypes {
    /// Records what reading `file` found: its code type, or none. A file that can't be read as a
    /// view, or whose code type the registry doesn't hold, keeps the code type it had, so a type is
    /// still built from it, and the problems reported, until a save fixes it.
    fn map(&mut self, file: &Path, read: Result<Option<&'static TypeInfo>, UnknownCodeType>) {
        if let Ok(code_type) = read {
            self.set(file, code_type);
        }
    }

    /// Records that `file` names `code_type`, or no code type, in place of what it named before:
    /// every path the file was found at moves with it, or is dropped with it. A path that now
    /// reaches another file leaves the one it reached. Another file of that type with no path that
    /// is still a file, as after a rename, is forgotten; when one that has remains, the type has no
    /// one file, which is logged.
    fn set(&mut self, file: &Path, code_type: Option<&'static TypeInfo>) {
        let resolved = canonical(file);
        let mut paths = Vec::new();
        self.reach(file, &resolved, |known| paths.append(&mut known.paths));
        let Some(code_type) = code_type else {
            return;
        };
        let mut view = ViewFile { resolved, paths };
        view.add(file);
        let files = self.files.entry(code_type.rust_path).or_default();
        files.retain(|known| known.present().is_some());
        files.push(view);
        if files.len() > 1 {
            let named: Vec<_> = files
                .iter()
                .filter_map(ViewFile::present)
                .map(|path| shown(path))
                .collect();
            log::warn!(
                "`{}` is the code type of several view files, {}; it builds compiled until one of them changes",
                code_type.rust_path,
                named.join(", ")
            );
        }
    }

    /// Records `file` as one more path of the file at `resolved`, its path with its links resolved,
    /// when the map holds that file, as reading `file` would, without reading it.
    fn add_path(&mut self, file: &Path, resolved: &Path) {
        self.reach(file, resolved, |known| known.add(file));
    }

    /// Hands the file at `resolved` to `found`, drops `file` from every other file's paths, since
    /// it reaches `resolved` now, and forgets each file left with no path.
    fn reach(&mut self, file: &Path, resolved: &Path, mut found: impl FnMut(&mut ViewFile)) {
        self.files.retain(|_, files| {
            files.retain_mut(|known| {
                if known.resolved == resolved {
                    found(known);
                } else {
                    known.paths.retain(|path| path != file);
                }
                !known.paths.is_empty()
            });
            !files.is_empty()
        });
    }

    /// The path of the one file that names the code type at `rust_path` and still has a path that
    /// is a file, or none when no such file does, as once its view was removed, or several do, in
    /// which case the type builds compiled.
    fn file_of(&self, rust_path: &str) -> Option<PathBuf> {
        let mut present = self
            .files
            .get(rust_path)?
            .iter()
            .filter_map(ViewFile::present);
        let path = present.next()?;
        present.next().is_none().then(|| path.clone())
    }
}

/// `path` with its links resolved, so a file reached through two paths is one file; `path` as given
/// when it can't be resolved, as when it was removed.
fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Whether `file` is a view: a `.xaml` file.
fn is_view(file: &Path) -> bool {
    file.extension()
        .is_some_and(|extension| extension == Xaml::EXTENSION)
}

/// Whether `path` is a folder, not a link to one, as [`find_views`] tells them apart.
fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// The views under `dir`, in path order: the regular files, as [`reload_due`] loads. A folder that
/// can't be read has none, and a link to a folder isn't followed, as the watcher doesn't follow
/// one, so a link back to an ancestor can't loop.
fn find_views(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<(PathBuf, bool)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| Some((entry.path(), entry.file_type().ok()?.is_dir())))
        .collect();
    entries.sort();
    let mut views = Vec::new();
    for (path, is_dir) in entries {
        if is_dir {
            views.extend(find_views(&path));
        } else if is_view(&path) && path.is_file() {
            views.push(path);
        }
    }
    views
}

/// Builds the view of the code type `T` in `tree`: from the file that names `T` when the current
/// thread's service maps one, or else, and whenever that load fails, with its compiled `build`. A
/// failed load is handed to `on_reload` and leaves no node in the tree. The current service records
/// the view, so a reload of its file swaps it.
pub(crate) fn create_view<T: ElementKind + UiType>(
    tree: &mut UiTree,
    build: fn(&mut UiTree) -> Handle<T>,
) -> Handle<T> {
    let view = from_file::<T>(tree).unwrap_or_else(|| build(tree));
    SERVICE.with(|service| {
        if let Some(service) = service.borrow_mut().as_mut() {
            service.record(tree, T::TYPE_INFO, view.id());
        }
    });
    view
}

/// Builds the view of the code type `T` in `tree` from the file that names `T`, when the current
/// thread's service maps one and it loads; a failed load is handed to `on_reload`.
fn from_file<T: ElementKind + UiType>(tree: &mut UiTree) -> Option<Handle<T>> {
    let rust_path = T::TYPE_INFO.rust_path;
    let loaded = SERVICE.with(|service| {
        let mut service = service.borrow_mut();
        let service = service.as_mut()?;
        let file = service.code_types.file_of(rust_path)?;
        Some(service.load(tree, file, T::TYPE_INFO))
    })?;
    match loaded {
        Loaded::View(view) => Some(
            tree.handle::<T>(view.root)
                .expect("`load` keeps only a view built as the code type it was asked for"),
        ),
        Loaded::Failed(reload) => {
            report(tree, reload);
            None
        }
    }
}

/// Hands `reload` to the service's `on_reload`, or, while the service has lent it out, queues it
/// for whoever holds it, which hands it on once it returns.
fn report(tree: &mut UiTree, reload: Reload) {
    let lent = SERVICE.with(|service| {
        let mut service = service.borrow_mut();
        let service = service.as_mut()?;
        match service.on_reload.take() {
            Some(on_reload) => Some((service.id, on_reload, reload)),
            None => {
                service.pending.push_back(reload);
                None
            }
        }
    });
    if let Some((id, mut on_reload, reload)) = lent {
        deliver(tree, id, &mut on_reload, reload);
        give_back(id, on_reload);
    }
}

/// Calls `on_reload`, which the service `id` lent out, with `reload`, then with each report made
/// while it ran, in order. The reports of a service that `on_reload` stopped or replaced are left
/// with it.
fn deliver(tree: &mut UiTree, id: u64, on_reload: &mut OnReload, reload: Reload) {
    let mut next = Some(reload);
    while let Some(reload) = next {
        on_reload(tree, reload);
        next = with_service(id, |service| service.pending.pop_front()).flatten();
    }
}

/// Puts `on_reload` back in the service `id`, unless `on_reload` stopped or replaced it.
fn give_back(id: u64, on_reload: OnReload) {
    with_service(id, |service| service.on_reload = Some(on_reload));
}

/// Runs `f` on the current service, when it's the one with `id`.
fn with_service<R>(id: u64, f: impl FnOnce(&mut Service) -> R) -> Option<R> {
    SERVICE.with(|service| {
        service
            .borrow_mut()
            .as_mut()
            .filter(|service| service.id == id)
            .map(f)
    })
}

/// Processes the current service's pending files without updating the window overlays.
/// Loads each file once by its first reported path, maps the other paths to it, swaps the live
/// views of its code type and calls `on_reload`. A path that no longer names a file skips the
/// callback and clears any matching failure. If the callback stops or replaces the service,
/// the remaining files in that batch belong to the old service and are skipped.
pub fn reload_due(tree: &mut UiTree) {
    let taken = SERVICE.with(|service| {
        let mut service = service.borrow_mut();
        let service = service.as_mut()?;
        service.receive();
        if service.due.is_empty() {
            return None;
        }
        let on_reload = service.on_reload.take()?;
        Some((service.id, std::mem::take(&mut service.due), on_reload))
    });
    let Some((id, due, mut on_reload)) = taken else {
        return;
    };
    let mut loaded = HashSet::new();
    for file in due {
        if !file.is_file() {
            with_service(id, |service| service.clear(&file));
            continue;
        }
        let resolved = canonical(&file);
        if loaded.contains(&resolved) {
            with_service(id, |service| service.code_types.add_path(&file, &resolved));
            continue;
        }
        loaded.insert(resolved);
        let Some(reload) = with_service(id, |service| service.swap(tree, file)) else {
            break;
        };
        deliver(tree, id, &mut on_reload, reload);
    }
    give_back(id, on_reload);
}

/// The watcher thread of the folder `dir`: debounces the changed view files and the folders that
/// appeared of `events`, and hands each due view, every view under a due folder included
/// ([`Debounce::due_views`]), to `post`, which sends it to the service, until the watcher is
/// dropped. A rescan calls `rewatch` at once, so the folder can be watched again before the views
/// the rescan counts are due. An error the watcher reports is logged as a warning, since changes
/// may have been missed.
pub fn watch(
    dir: &Path,
    events: &Receiver<notify::Result<Event>>,
    mut post: impl FnMut(PathBuf),
    mut rewatch: impl FnMut(),
) {
    #[cfg(feature = "testing")]
    let _running = testing::Running::new();
    let mut debounce = Debounce::default();
    loop {
        let received = match debounce.next_due() {
            Some(due) => events.recv_timeout(due.saturating_duration_since(Instant::now())),
            None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match received {
            Ok(Ok(event)) => {
                if event.need_rescan() {
                    rewatch();
                }
                let now = Instant::now();
                for file in changed_views(dir, event) {
                    debounce.push(file, now);
                }
            }
            Ok(Err(error)) => log::warn!(
                "view hot reload may have missed changes in {}: the watcher failed: {}",
                shown(dir),
                Chain(&error)
            ),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let due = debounce.take_due(Instant::now());
        for file in debounce.due_views(due) {
            post(file);
        }
    }
}

/// The `.xaml` files `event` created, wrote or renamed to, and the folders it created or renamed
/// to; removals, renames away and metadata changes don't count. A rename whose side is unknown, as
/// macOS reports each one, counts both paths: the one renamed away is no longer a file when it's
/// due, and isn't loaded. A folder counts because nothing reports the views it brings, which
/// [`Debounce::due_views`] lists once it's due; one only written to, as Windows reports a folder
/// whose entries changed, doesn't, even when it's named as a view, and a link to a folder isn't
/// followed. A rescan, which the watcher asks for once it has lost events, as when its queue
/// overflowed, counts `dir`, the watched folder, so every view under it loads again and maps its
/// code type afresh; [`watch`] asks for the folder to be watched again on a rescan, apart from
/// this.
pub fn changed_views(dir: &Path, event: Event) -> impl Iterator<Item = PathBuf> {
    let (paths, appeared) = match event.kind {
        _ if event.need_rescan() => (vec![dir.to_path_buf()], true),
        EventKind::Create(_)
        | EventKind::Modify(ModifyKind::Name(RenameMode::To | RenameMode::Any)) => {
            (event.paths, true)
        }
        EventKind::Modify(ModifyKind::Any | ModifyKind::Data(_) | ModifyKind::Other) => {
            (event.paths, false)
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => {
            (event.paths.into_iter().skip(1).collect(), true)
        }
        _ => (Vec::new(), false),
    };
    paths.into_iter().filter(move |path| {
        if appeared {
            is_view(path) || is_folder(path)
        } else {
            is_view(path) && !is_folder(path)
        }
    })
}

/// The changed files and appeared folders the watcher thread waits on, each until 100 ms have
/// passed since its last change.
#[derive(Debug, Default)]
pub struct Debounce {
    due: HashMap<PathBuf, Instant>,
}

impl Debounce {
    /// Records that `path` changed at `now`, which puts its load off to `INTERVAL` after it.
    pub fn push(&mut self, path: PathBuf, now: Instant) {
        self.due.insert(path, now + INTERVAL);
    }

    /// When the next file is due, if any is waiting.
    pub fn next_due(&self) -> Option<Instant> {
        self.due.values().min().copied()
    }

    /// Removes and returns the files due at `now`, in path order.
    pub fn take_due(&mut self, now: Instant) -> Vec<PathBuf> {
        let mut due: Vec<PathBuf> = self
            .due
            .extract_if(|_, at| *at <= now)
            .map(|(path, _)| path)
            .collect();
        due.sort();
        due
    }

    /// The view files that the paths `due`, taken from it, name, in path order: each file as it is,
    /// and every view under each folder, as the start scan lists them, read now, so a view written
    /// into the folder after the watcher named it, and before the watcher watched it, counts. A
    /// view under a folder that still waits here under its own path or a folder above it, as a
    /// subfolder the watcher reported on its own, is left out, since it comes when that entry is
    /// due, so each burst of writes posts it once; a view named on its own and under a folder in
    /// one batch counts once.
    pub fn due_views(&self, due: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
        let views: BTreeSet<PathBuf> = due
            .into_iter()
            .flat_map(|path| {
                if is_folder(&path) {
                    find_views(&path)
                        .into_iter()
                        .filter(|view| !self.due.keys().any(|waiting| view.starts_with(waiting)))
                        .collect()
                } else {
                    vec![path]
                }
            })
            .collect();
        views.into_iter().collect()
    }
}

/// Helpers for tests and benchmarks that drive the watcher, process reloads, inspect recorded
/// views and logs, and exercise the runner's overlay updates. Outside the stable API.
#[cfg(feature = "testing")]
pub mod testing {
    pub use super::overlay::{Overlay, Revision, overlay_text, show_overlay};
    use super::{
        NamespaceMap, Outbox, Reload, Renderer, Runner, SERVICE, UiTree, UiType, start_service,
    };
    use log::{Level, LevelFilter, Log, Metadata, Record};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, Once, PoisonError};
    use std::thread::{self, ThreadId};
    use std::time::Duration;

    pub use super::{Debounce, INTERVAL, changed_views, reload_due, watch};

    /// How long a test waits for a reload before it gives up.
    pub const DEADLINE: Duration = Duration::from_secs(2);

    /// How long a test waits after a reload for one it doesn't expect, three times the debounce
    /// interval.
    pub const QUIET: Duration = INTERVAL.saturating_mul(3);

    /// Starts hot reload as [`HotReload::start`](crate::xaml::HotReload::start) does, in every
    /// build: the benches run in the `bench` profile, which has no debug assertions.
    pub fn start(
        namespaces: NamespaceMap,
        dir: Option<impl AsRef<Path>>,
        on_reload: impl FnMut(&mut UiTree, Reload) + 'static,
    ) {
        start_service(
            namespaces,
            dir.as_ref().map(AsRef::as_ref),
            Box::new(on_reload),
        );
    }

    /// Registers hot reload's after-drain hook on `runner` as [`run`](crate::run) does, so a bench
    /// can time the registration and the runner's drop apart from the run.
    pub fn register<R: Renderer>(runner: &mut Runner<R>) {
        super::register(runner, super::BuildGuard::new());
    }

    /// Sends `file` to the current service as its watcher thread sends a due view: through the
    /// service's channel, posting a wake when none waits. With no service, nothing is sent.
    pub fn report_due(file: PathBuf) {
        if let Some(outbox) = outbox() {
            outbox.due(file);
        }
    }

    /// Sends the current service what its watcher thread sends on a rescan: on Linux and Android a
    /// request to watch the folder again, which the next [`reload_due`] answers; elsewhere nothing.
    pub fn report_rescan() {
        if let Some(outbox) = outbox() {
            outbox.rescan();
        }
    }

    /// The diagnostic lines the current service has to show in each window.
    pub fn failing() -> Vec<String> {
        SERVICE.with(|service| {
            service
                .borrow()
                .as_ref()
                .map_or_else(Vec::new, super::Service::overlay_lines)
        })
    }

    /// How many views of the code type `T` the current service has recorded: each view `create`
    /// built while it ran, less ids the tree no longer held or held as another type when the
    /// service last pruned the record. Zero without a service.
    pub fn recorded<T: UiType>() -> usize {
        SERVICE.with(|service| {
            service.borrow().as_ref().map_or(0, |service| {
                service
                    .views
                    .get(T::TYPE_INFO.rust_path)
                    .map_or(0, Vec::len)
            })
        })
    }

    /// The way to the current service that its watcher thread has, if a service runs.
    fn outbox() -> Option<Outbox> {
        SERVICE.with(|service| {
            service
                .borrow()
                .as_ref()
                .map(|service| service.inbox.outbox.clone())
        })
    }

    /// The folder the service watches for `views`: its resolved path, the one [`watch`] and
    /// [`changed_views`] take.
    ///
    /// # Panics
    ///
    /// Panics when `views` can't be resolved, as when it doesn't exist.
    #[must_use]
    pub fn watched_folder(views: &Path) -> PathBuf {
        fs::canonicalize(views).expect("the views folder")
    }

    /// Makes the folder `sub` under a watched folder where the watcher doesn't watch it, as one
    /// made while the watcher lost events: made unreadable, so the watcher can't watch it when it
    /// reports it made, then readable once three debounce intervals have passed. Linux and Android
    /// only, whose watcher watches folder by folder.
    ///
    /// # Panics
    ///
    /// Panics when `sub` can't be made, or its mode changed, and, leaving `sub` readable, when the
    /// current user may read a folder of mode 0, as root may: the suite runs as a non-root user.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub fn make_unseen_subfolder(sub: &Path) {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let readable = || {
            fs::set_permissions(sub, fs::Permissions::from_mode(0o755))
                .expect("the subfolder readable")
        };
        fs::DirBuilder::new()
            .mode(0o000)
            .create(sub)
            .expect("a subfolder no one may read");
        if fs::read_dir(sub).is_ok() {
            readable();
            panic!(
                "this user may read a folder of mode 0, as root may: run the suite as a non-root user"
            );
        }
        thread::sleep(INTERVAL.saturating_mul(3));
        readable();
    }

    /// Saves `file` as `text` the way editors do: writes a file beside it that isn't a view, then
    /// renames it over `file`. A plain write truncates the file first, which the watcher can report
    /// apart from the write, and the view then loads empty.
    ///
    /// # Panics
    ///
    /// Panics when the file beside it can't be written, or renamed over `file`.
    pub fn save(file: &Path, text: &str) {
        let mut saving = file.as_os_str().to_owned();
        saving.push(".saving");
        fs::write(&saving, text).expect("the view's new text");
        fs::rename(&saving, file).expect("the view saved");
    }

    /// Writes `file` as `text` in place, as some editors save: truncates it, then writes the text.
    ///
    /// # Panics
    ///
    /// Panics when `file` can't be written.
    pub fn write_in_place(file: &Path, text: &str) {
        fs::write(file, text).expect("the view's new text");
    }

    /// Writes `file` as `text` with `write`, such as [`save`] or [`write_in_place`], `times` times,
    /// 10 ms apart.
    pub fn write_rapidly(file: &Path, text: &str, times: usize, write: fn(&Path, &str)) {
        for _ in 0..times {
            write(file, text);
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// The path the watcher reports for the view `name` under `views`, as [`report_due`] takes it:
    /// under the folder's resolved path, which the service watches, with `name` as given, so a link
    /// there stays the link's path.
    ///
    /// # Panics
    ///
    /// Panics when `views` can't be resolved, as when it doesn't exist.
    #[must_use]
    pub fn reported_path(views: &Path, name: &str) -> PathBuf {
        watched_folder(views).join(name)
    }

    /// The watcher threads running; nothing else depends on it, so it's counted relaxed.
    static WATCHERS: AtomicUsize = AtomicUsize::new(0);

    /// How many watcher threads run, in the process.
    pub fn watchers() -> usize {
        WATCHERS.load(Ordering::Relaxed)
    }

    /// The log lines every thread wrote since [`capture_logs`], each with its thread and level.
    static LINES: Mutex<Vec<(ThreadId, Level, String)>> = Mutex::new(Vec::new());

    /// A logger that keeps every line in `LINES`.
    struct Capture;

    impl Log for Capture {
        fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
            true
        }

        fn log(&self, record: &Record<'_>) {
            let line = (
                thread::current().id(),
                record.level(),
                record.args().to_string(),
            );
            LINES
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(line);
        }

        fn flush(&self) {}
    }

    /// Installs a logger that keeps every line at every level, the first time it's called; the
    /// process's logger, so no other may be installed.
    ///
    /// # Panics
    ///
    /// Panics when the process already has another logger.
    pub fn capture_logs() {
        static INSTALL: Once = Once::new();
        INSTALL.call_once(|| {
            log::set_logger(&Capture).expect("no other logger in this process");
            log::set_max_level(LevelFilter::Trace);
        });
    }

    /// The lines the current thread logged since [`capture_logs`], each with its level.
    #[must_use]
    pub fn logged() -> Vec<(Level, String)> {
        let current = thread::current().id();
        LINES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(thread, _, _)| *thread == current)
            .map(|(_, level, line)| (*level, line.clone()))
            .collect()
    }

    /// Counts a watcher thread while it lives.
    pub(super) struct Running;

    impl Running {
        /// Counts the current thread as a watcher until the guard drops.
        pub(super) fn new() -> Running {
            WATCHERS.fetch_add(1, Ordering::Relaxed);
            Running
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            WATCHERS.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, DataChange, Flag, MetadataKind, RemoveKind};
    use pretty_assertions::assert_eq;

    /// The milliseconds `at` is after `start`.
    fn millis(start: Instant, at: Instant) -> u128 {
        at.duration_since(start).as_millis()
    }

    /// The view files an event of `kind` on `paths` counts as changed.
    fn changed(kind: EventKind, paths: &[&str]) -> Vec<PathBuf> {
        let event = paths.iter().fold(Event::new(kind), |event, path| {
            event.add_path(PathBuf::from(path))
        });
        changed_views(Path::new("views"), event).collect()
    }

    // Three changes 40 ms apart make the file due once, 100 ms after the last, and not before.
    #[test]
    fn a_burst_of_changes_is_due_once_after_the_last() {
        let start = Instant::now();
        let file = PathBuf::from("views/card.xaml");
        let mut debounce = Debounce::default();

        for step in 0..3 {
            debounce.push(file.clone(), start + Duration::from_millis(40 * step));
        }

        assert_eq!(debounce.next_due().map(|due| millis(start, due)), Some(180));
        assert_eq!(
            debounce.take_due(start + Duration::from_millis(179)),
            Vec::<PathBuf>::new()
        );
        assert_eq!(
            debounce.take_due(start + Duration::from_millis(180)),
            [file]
        );
        assert_eq!(debounce.next_due(), None);
        assert_eq!(
            debounce.take_due(start + Duration::from_millis(500)),
            Vec::<PathBuf>::new()
        );
    }

    // Each file waits on its own changes: a change to one doesn't put the other off.
    #[test]
    fn files_are_due_apart() {
        let start = Instant::now();
        let card = PathBuf::from("views/card.xaml");
        let list = PathBuf::from("views/list.xaml");
        let mut debounce = Debounce::default();

        debounce.push(card.clone(), start);
        debounce.push(list.clone(), start + Duration::from_millis(50));
        debounce.push(list.clone(), start + Duration::from_millis(90));

        assert_eq!(debounce.next_due().map(|due| millis(start, due)), Some(100));
        assert_eq!(
            debounce.take_due(start + Duration::from_millis(100)),
            [card]
        );
        assert_eq!(debounce.next_due().map(|due| millis(start, due)), Some(190));
        assert_eq!(
            debounce.take_due(start + Duration::from_millis(190)),
            [list]
        );
    }

    // Files due together come out in path order, whatever order they changed in.
    #[test]
    fn files_due_together_come_in_path_order() {
        let start = Instant::now();
        let files: Vec<PathBuf> = (0..8)
            .map(|index| PathBuf::from(format!("views/{index}.xaml")))
            .collect();
        let mut debounce = Debounce::default();

        for file in files.iter().rev() {
            debounce.push(file.clone(), start);
        }

        assert_eq!(debounce.take_due(start + INTERVAL), files);
    }

    // With nothing changed, nothing is due and the thread has no deadline to wait for.
    #[test]
    fn nothing_changed_is_nothing_due() {
        let mut debounce = Debounce::default();

        assert_eq!(debounce.next_due(), None);
        assert_eq!(debounce.take_due(Instant::now()), Vec::<PathBuf>::new());
    }

    // Creating, writing and renaming to a view file count, as do the writes Windows reports without
    // a kind and macOS's renames, whose side it doesn't say; other files, removals, renames away
    // and metadata changes don't.
    #[test]
    fn only_written_view_files_count() {
        let write = EventKind::Modify(ModifyKind::Data(DataChange::Content));
        let one = [PathBuf::from("a.xaml")];

        assert_eq!(
            changed(EventKind::Modify(ModifyKind::Any), &["a.xaml", "b.rs"]),
            one
        );
        assert_eq!(
            changed(EventKind::Modify(ModifyKind::Other), &["a.xaml", "b.rs"]),
            one
        );
        assert_eq!(
            changed(
                EventKind::Modify(ModifyKind::Name(RenameMode::Any)),
                &["a.xaml", "b.rs"]
            ),
            one
        );

        assert_eq!(
            changed(EventKind::Create(CreateKind::File), &["a.xaml"]),
            [PathBuf::from("a.xaml")]
        );
        assert_eq!(
            changed(write, &["a.xaml", "a.xaml~", "b.rs"]),
            [PathBuf::from("a.xaml")]
        );
        assert_eq!(
            changed(
                EventKind::Modify(ModifyKind::Name(RenameMode::To)),
                &["a.xaml"]
            ),
            [PathBuf::from("a.xaml")]
        );
        assert_eq!(
            changed(
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
                &["a.xaml.tmp", "a.xaml"]
            ),
            [PathBuf::from("a.xaml")]
        );
        assert_eq!(
            changed(
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
                &["a.xaml", "a.xaml.bak"]
            ),
            Vec::<PathBuf>::new()
        );
        assert_eq!(
            changed(
                EventKind::Modify(ModifyKind::Name(RenameMode::From)),
                &["a.xaml"]
            ),
            Vec::<PathBuf>::new()
        );
        assert_eq!(
            changed(EventKind::Remove(RemoveKind::File), &["a.xaml"]),
            Vec::<PathBuf>::new()
        );
        assert_eq!(
            changed(
                EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any)),
                &["a.xaml"]
            ),
            Vec::<PathBuf>::new()
        );
        assert_eq!(
            changed(EventKind::Other, &["a.xaml"]),
            Vec::<PathBuf>::new()
        );
    }

    // A rescan, which the watcher asks for once it has lost events, names no path and counts the
    // watched folder.
    #[test]
    fn a_rescan_counts_the_folder() {
        let views = tempfile::tempdir().expect("a views folder");
        let rescan = Event::new(EventKind::Other).set_flag(Flag::Rescan);

        assert_eq!(
            changed_views(views.path(), rescan).collect::<Vec<_>>(),
            [views.path()]
        );
    }

    /// A temporary views folder holding the folder `cards`, with a view in its subfolder `sub` and
    /// a file that isn't a view, and the paths of the folder and of the view.
    fn folder_of_views() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let views = tempfile::tempdir().expect("a views folder");
        let cards = views.path().join("cards");
        fs::create_dir_all(cards.join("sub")).expect("a folder of views");
        fs::write(cards.join("notes.txt"), "").expect("a file");
        fs::write(cards.join("sub/b.xaml"), "").expect("a view file");
        let view = cards.join("sub/b.xaml");
        (views, cards, view)
    }

    // A folder renamed into the folder, as Linux reports one moved in and the new side of one
    // renamed there, and as macOS reports a rename, counts; a folder only written to, as Windows
    // reports one whose entries changed, doesn't, even when it's named as a view.
    #[test]
    fn a_folder_renamed_in_counts() {
        let (views, cards, _) = folder_of_views();
        let renamed = |mode, paths: Vec<PathBuf>| {
            let event = paths.into_iter().fold(
                Event::new(EventKind::Modify(ModifyKind::Name(mode))),
                Event::add_path,
            );
            changed_views(views.path(), event).collect::<Vec<_>>()
        };
        let gone = views.path().join("old");
        let named_as_view = views.path().join("a.xaml");
        fs::create_dir(&named_as_view).expect("a folder named as a view");
        let written = |folder: &Path| {
            changed_views(
                views.path(),
                Event::new(EventKind::Modify(ModifyKind::Any)).add_path(folder.to_path_buf()),
            )
            .collect::<Vec<_>>()
        };

        assert_eq!(
            renamed(RenameMode::To, vec![cards.clone()]),
            [cards.as_path()]
        );
        assert_eq!(
            renamed(RenameMode::Both, vec![gone.clone(), cards.clone()]),
            [cards.as_path()]
        );
        assert_eq!(
            renamed(RenameMode::Any, vec![gone, cards.clone()]),
            [cards.as_path()]
        );
        assert_eq!(
            renamed(RenameMode::From, vec![cards.clone()]),
            Vec::<PathBuf>::new()
        );
        assert_eq!(written(&cards), Vec::<PathBuf>::new());
        assert_eq!(written(&named_as_view), Vec::<PathBuf>::new());
    }

    // A folder created in the folder counts, as one copied in is reported.
    #[test]
    fn a_folder_created_in_counts() {
        let (views, cards, _) = folder_of_views();
        let created = Event::new(EventKind::Create(CreateKind::Folder)).add_path(cards.clone());

        assert_eq!(
            changed_views(views.path(), created).collect::<Vec<_>>(),
            [cards]
        );
    }

    // A due folder counts every view under it, in its subfolders too, as the start scan finds them,
    // and a due file counts as itself, removed or not; a view due on its own and under a due folder
    // counts once, and all come in path order.
    #[test]
    fn a_due_folder_counts_every_view_under_it_once() {
        let (views, cards, view) = folder_of_views();
        let removed = views.path().join("a.xaml");

        assert_eq!(
            Debounce::default().due_views([removed.clone(), view.clone(), cards]),
            [removed, view]
        );
    }

    // A view under a due folder that still waits under its own path is left out: it comes when its
    // own entry is due, so it's posted once.
    #[test]
    fn a_due_folder_leaves_out_a_view_still_waiting_on_its_own() {
        let (_views, cards, view) = folder_of_views();
        let other = cards.join("c.xaml");
        fs::write(&other, "").expect("a view file");
        let mut debounce = Debounce::default();
        debounce.push(view, Instant::now());

        assert_eq!(debounce.due_views([cards]), [other]);
    }

    // A view under a due folder that is under a folder still waiting, as a subfolder the watcher
    // reported on its own, is left out: it comes when that folder is due, so it's posted once.
    #[test]
    fn a_due_folder_leaves_out_the_views_of_a_subfolder_still_waiting() {
        let (_views, cards, view) = folder_of_views();
        let other = cards.join("c.xaml");
        fs::write(&other, "").expect("a view file");
        let mut debounce = Debounce::default();
        debounce.push(
            view.parent().expect("the view's folder").to_path_buf(),
            Instant::now(),
        );

        assert_eq!(debounce.due_views([cards]), [other]);
    }

    // A link to a folder made in the folder isn't followed, as the scan doesn't follow one: it
    // counts no view.
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_made_in_counts_no_view() {
        let (views, cards, _) = folder_of_views();
        let link = views.path().join("link");
        std::os::unix::fs::symlink(&cards, &link).expect("a link to the folder");
        let created = Event::new(EventKind::Create(CreateKind::Any)).add_path(link);

        assert_eq!(
            changed_views(views.path(), created).collect::<Vec<_>>(),
            Vec::<PathBuf>::new()
        );
    }

    // The scan lists regular files only: a `.xaml` entry that isn't one, here a named pipe, which a
    // read would wait on for ever, isn't listed, and the scan never opens it.
    #[cfg(unix)]
    #[test]
    fn the_scan_lists_only_regular_view_files() {
        let views = tempfile::tempdir().expect("a views folder");
        let view = views.path().join("b.xaml");
        fs::write(&view, "").expect("a view file");
        let pipe = views.path().join("a.xaml");
        let made = std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .expect("mkfifo runs");
        assert!(made.success(), "a named pipe");

        assert_eq!(find_views(views.path()), [view]);
    }

    // Each step that keeps hot reload from starting names itself, and its cause is the source.
    #[test]
    fn a_start_error_names_its_step_and_keeps_its_cause() {
        let errors = [
            StartError::Loader(RegistryError {
                duplicates: Vec::new(),
            }),
            StartError::Watch(notify::Error::generic("no folder")),
            StartError::Thread(std::io::Error::other("no thread")),
        ];

        assert_eq!(
            errors.iter().map(ToString::to_string).collect::<Vec<_>>(),
            [
                "the view loader can't be made",
                "the folder can't be watched",
                "the watcher thread can't start"
            ]
        );
        assert!(
            errors
                .iter()
                .all(|error| std::error::Error::source(error).is_some())
        );
    }
}
