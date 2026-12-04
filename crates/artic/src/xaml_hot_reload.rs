//! View hot reload: [`HotReload`] watches the app's views folder from a thread of its own, and
//! each view file saved there loads again on the UI thread.
//!
//! The watcher thread holds only paths. For each file whose writes have stopped for
//! [`INTERVAL`], it posts a task with [`Dispatcher::post`] that records the file as due; the
//! runner's after-drain hook, [`reload_due`], then loads each due file into the tree and hands the
//! result to the app's `on_reload`.

use super::{Loader, NamespaceMap};
use crate::view::{Diagnostics, LoadedView, RegistryError, SourceMap};
use artic_core::dispatcher::Dispatcher;
use artic_core::error::Chain;
use artic_core::tree::{Handle, NodeId, UiTree};
use artic_diagnostics::{Diagnostic, SourceId, Span};
use artic_element::ElementKind;
use notify::event::{ModifyKind, RenameMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use std::{fs, thread};

/// How long a view file must go unwritten before it loads again: editors write a file several
/// times in one save, and each burst of writes loads it once.
const INTERVAL: Duration = Duration::from_millis(100);

/// The id of the next service, which tells it from the one it replaces.
static NEXT_SERVICE: AtomicU64 = AtomicU64::new(0);

type OnReload = Box<dyn FnMut(&mut UiTree, Reload)>;

/// Whether the node is of the code type a view was first built as.
type IsRoot = fn(&UiTree, NodeId) -> bool;

thread_local! {
  /// The UI thread's service, from the last [`start_service`].
  static SERVICE: RefCell<Option<Service>> = const { RefCell::new(None) };
}

/// A view file loaded again after it changed, as the app's `on_reload` gets it.
#[derive(Debug)]
pub struct Reload {
  /// The file, under the watched folder.
  pub file: PathBuf,
  /// The file's source, which the diagnostics render against.
  pub sources: SourceMap,
  /// The view, built in the tree and in nothing else, or every problem the file has, after which
  /// the tree holds no node the load made. `on_reload` owns a loaded view's nodes: it attaches the
  /// root to the tree or frees it with [`UiTree::free`]; a dropped one stays in the tree.
  pub result: Result<LoadedView, Diagnostics>,
}

/// Watches the app's views folder, and loads each view file saved there again on the UI thread,
/// handing it to the app.
///
/// An app starts it with [`hot_reload!`](crate::xaml::hot_reload) in its build closure, before it
/// creates a view, so its code types' `create` build the views under the folder from their files:
/// a view outside it, or one whose file fails to load, builds through its compiled `build`.
///
/// The watcher runs on a thread of its own and holds only paths; each burst of writes to a
/// `.xaml` file, once 100 ms pass with no other, posts a task to the UI thread, where the file
/// loads through a [`Loader`] and `on_reload` gets the result.
///
/// It holds nothing and isn't built: the service lives on the UI thread from
/// [`start`](HotReload::start).
#[derive(Debug)]
#[non_exhaustive]
pub struct HotReload;

impl HotReload {
  /// Starts watching `dir` and everything under it on the current thread, the UI thread, loading
  /// views with the URIs of `namespaces` and handing each reload to `on_reload`. A later call
  /// replaces this one and stops its watcher.
  ///
  /// Hot reload is a development aid that never stops the app: with no `dir`, or when the loader
  /// or the watcher can't be made, nothing is watched, the reason is logged, and every view builds
  /// through its compiled `build`.
  ///
  /// It runs in debug builds only: in a release build `start` watches nothing, as with no `dir`.
  /// That's the facade's own build, which Cargo builds with the app's profile; a custom profile
  /// that turns `debug_assertions` on for the app and off for its dependencies, or the reverse,
  /// follows the facade's.
  pub fn start(namespaces: NamespaceMap, dir: Option<impl AsRef<Path>>, on_reload: impl FnMut(&mut UiTree, Reload) + 'static) {
    let dir = dir.as_ref().map(AsRef::as_ref).filter(|_| cfg!(debug_assertions));
    start_service(namespaces, dir, Box::new(on_reload));
  }
}

/// Puts the service watching `dir` on the current thread, in place of the last one, or none when
/// there's no `dir` or the service can't be made, logging why.
fn start_service(namespaces: NamespaceMap, dir: Option<&Path>, on_reload: OnReload) {
  let service = match dir {
    Some(dir) => match Service::new(namespaces, dir, on_reload) {
      Ok(service) => Some(service),
      Err(error) => {
        log::warn!("view hot reload is off for {}: {}", dir.display(), Chain(&error));
        None
      }
    },
    None => {
      log::debug!("view hot reload is off: this is a release build, or no views folder was compiled");
      None
    }
  };
  SERVICE.with(|current| current.replace(service));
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

/// The UI thread's hot reload: its id, the watched folder, its loader, the code type each view was
/// first built as, the files due, the app's `on_reload` (none while it's lent out) and the reports
/// made meanwhile, and the watcher, whose drop ends its thread.
struct Service {
  id: u64,
  dir: PathBuf,
  loader: Loader,
  roots: HashMap<PathBuf, IsRoot>,
  due: Vec<PathBuf>,
  on_reload: Option<OnReload>,
  pending: VecDeque<Reload>,
  _watcher: RecommendedWatcher,
}

impl Service {
  /// The service watching `dir`, or the reason it can't: the loader, the watcher or its thread
  /// can't be made.
  fn new(namespaces: NamespaceMap, dir: &Path, on_reload: OnReload) -> Result<Service, StartError> {
    let dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let loader = Loader::new(namespaces)?;
    let (sender, events) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(sender)?;
    watcher.watch(&dir, RecursiveMode::Recursive)?;
    thread::Builder::new()
      .name("artic-hot-reload".to_owned())
      .spawn(move || watch(&events, |file| Dispatcher::post(move || mark_due(file))))
      .map_err(StartError::Thread)?;
    log::debug!("watching views in {}", dir.display());
    Ok(Service {
      id: NEXT_SERVICE.fetch_add(1, Ordering::Relaxed),
      dir,
      loader,
      roots: HashMap::new(),
      due: Vec::new(),
      on_reload: Some(on_reload),
      pending: VecDeque::new(),
      _watcher: watcher,
    })
  }

  /// The canonical path of `file` when it's under the watched folder; an empty `file`, as a view
  /// built with no source has, never is.
  fn watched(&self, file: &str) -> Option<PathBuf> {
    let path = canonical(Path::new(file));
    if path.starts_with(&self.dir) { Some(path) } else { None }
  }

  /// Loads `file` into `tree`, checking that its root is still the code type it was first built
  /// as, and logs how it went.
  fn load(&self, tree: &mut UiTree, file: PathBuf) -> Reload {
    let started = Instant::now();
    let mut sources = SourceMap::new();
    let result = match fs::read_to_string(&file) {
      Ok(text) => {
        let source = sources.add(&file, text);
        self
          .loader
          .load(tree, &sources, source)
          .and_then(|view| self.check_root(tree, &file, source, view))
      }
      Err(error) => {
        let source = sources.add(&file, "");
        Err(problem(source, format!("the view can't be read: {error}")))
      }
    };
    match &result {
      Ok(_) => log::debug!("loaded {} in {:?}", file.display(), started.elapsed()),
      Err(diagnostics) => log::debug!(
        "{} has {} problems, found in {:?}",
        file.display(),
        diagnostics.len(),
        started.elapsed()
      ),
    }
    Reload { file, sources, result }
  }

  /// `view`, when its root is of the code type `file` was first built as; otherwise its nodes are
  /// freed and the mismatch is the problem.
  fn check_root(&self, tree: &mut UiTree, file: &Path, source: SourceId, view: LoadedView) -> Result<LoadedView, Diagnostics> {
    match self.roots.get(file) {
      Some(is_root) if !is_root(tree, view.root) => {
        tree.free(view.root);
        Err(problem(
          source,
          "the view's root is no longer the code type it was built as; restart the app to build the new one",
        ))
      }
      _ => Ok(view),
    }
  }
}

/// The canonical path of `path`; of a file that doesn't exist, its folder's canonical path with
/// the file's name, so a missing view is found under the watched folder as an existing one is.
/// `path` itself when neither can be resolved.
fn canonical(path: &Path) -> PathBuf {
  fs::canonicalize(path)
    .ok()
    .or_else(|| Some(fs::canonicalize(path.parent()?).ok()?.join(path.file_name()?)))
    .unwrap_or_else(|| path.to_path_buf())
}

/// One error at the start of `source`.
fn problem(source: SourceId, message: impl Into<String>) -> Diagnostics {
  Diagnostic::error(Span::new(source, 0, 0), message).into()
}

/// Whether `node` is a `T`.
fn is_root<T: ElementKind>(tree: &UiTree, node: NodeId) -> bool {
  tree.get_as::<T>(node).is_some()
}

/// Builds a code type's view in `tree`: from its source `file` when the current thread's service
/// watches it, or else, and whenever that load fails, with its compiled `build`. A failed load is
/// handed to `on_reload` and leaves no node in the tree.
pub(crate) fn create_view<T: ElementKind>(tree: &mut UiTree, file: &str, build: fn(&mut UiTree) -> Handle<T>) -> Handle<T> {
  let reload = SERVICE.with(|service| {
    let mut service = service.borrow_mut();
    let service = service.as_mut()?;
    let path = service.watched(file)?;
    service.roots.insert(path.clone(), is_root::<T>);
    Some(service.load(tree, path))
  });
  let Some(reload) = reload else {
    return build(tree);
  };
  if let Ok(view) = &reload.result {
    return tree
      .handle::<T>(view.root)
      .expect("`check_root` keeps only a view whose root is a `T`");
  }
  report(tree, reload);
  build(tree)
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
  SERVICE.with(|service| service.borrow_mut().as_mut().filter(|service| service.id == id).map(f))
}

/// The runner's after-drain hook: loads each file the watcher found due and hands it to
/// `on_reload`, which may create views itself, since the service lends it out meanwhile.
/// Once `on_reload` stops hot reload or starts it again, the files still due load no more: they
/// belong to the service the batch came from.
pub(crate) fn reload_due(tree: &mut UiTree) {
  let taken = SERVICE.with(|service| {
    let mut service = service.borrow_mut();
    let service = service.as_mut().filter(|service| !service.due.is_empty())?;
    let on_reload = service.on_reload.take()?;
    Some((service.id, std::mem::take(&mut service.due), on_reload))
  });
  let Some((id, due, mut on_reload)) = taken else {
    return;
  };
  for file in due {
    if !file.is_file() {
      continue;
    }
    let Some(reload) = with_service(id, |service| service.load(tree, file)) else {
      break;
    };
    deliver(tree, id, &mut on_reload, reload);
  }
  give_back(id, on_reload);
}

/// Records `file` as due on the UI thread, when the current service watches it.
pub fn mark_due(file: PathBuf) {
  SERVICE.with(|service| {
    if let Some(service) = service.borrow_mut().as_mut()
      && file.starts_with(&service.dir)
      && !service.due.contains(&file)
    {
      service.due.push(file);
    }
  });
}

/// The watcher thread: debounces the changed view files of `events` and hands each due one to
/// `post`, which posts it to the UI thread, until the watcher is dropped.
pub fn watch(events: &Receiver<notify::Result<Event>>, mut post: impl FnMut(PathBuf)) {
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
        let now = Instant::now();
        for file in changed_views(event) {
          debounce.push(file, now);
        }
      }
      Ok(Err(error)) => log::debug!("watching views failed: {}", Chain(&error)),
      Err(RecvTimeoutError::Timeout) => {}
      Err(RecvTimeoutError::Disconnected) => return,
    }
    for file in debounce.take_due(Instant::now()) {
      post(file);
    }
  }
}

/// The `.xaml` files `event` created, wrote or renamed to; removals, renames away and metadata
/// changes don't count. A rename whose side is unknown, as macOS reports each one, counts both
/// paths: the one renamed away is no longer a file when it's due, and isn't loaded.
pub fn changed_views(event: Event) -> impl Iterator<Item = PathBuf> {
  let files = match event.kind {
    EventKind::Create(_)
    | EventKind::Modify(
      ModifyKind::Any | ModifyKind::Data(_) | ModifyKind::Other | ModifyKind::Name(RenameMode::To | RenameMode::Any),
    ) => event.paths,
    EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => event.paths.into_iter().skip(1).collect(),
    _ => Vec::new(),
  };
  files
    .into_iter()
    .filter(|file| file.extension().is_some_and(|extension| extension == "xaml"))
}

/// The changed files the watcher thread waits on, each until 100 ms have passed since its last
/// change.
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
    let mut due: Vec<PathBuf> = self.due.extract_if(|_, at| *at <= now).map(|(path, _)| path).collect();
    due.sort();
    due
  }
}

/// The watcher thread's parts, for the facade's own tests and benches, and how many watcher threads
/// run. Not part of the stable API.
#[cfg(feature = "testing")]
pub mod testing {
  use super::{NamespaceMap, Reload, UiTree, start_service};
  use std::path::Path;
  use std::sync::atomic::{AtomicUsize, Ordering};

  pub use super::{Debounce, changed_views, mark_due, watch};

  /// Starts hot reload as [`HotReload::start`](super::HotReload::start) does, in every build: the
  /// benches run in the `bench` profile, which has no debug assertions.
  pub fn start(namespaces: NamespaceMap, dir: Option<impl AsRef<Path>>, on_reload: impl FnMut(&mut UiTree, Reload) + 'static) {
    start_service(namespaces, dir.as_ref().map(AsRef::as_ref), Box::new(on_reload));
  }

  /// The watcher threads running; nothing else depends on it, so it's counted relaxed.
  static WATCHERS: AtomicUsize = AtomicUsize::new(0);

  /// How many watcher threads run, in the process.
  pub fn watchers() -> usize {
    WATCHERS.load(Ordering::Relaxed)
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
  use notify::event::{CreateKind, DataChange, MetadataKind, RemoveKind};
  use pretty_assertions::assert_eq;

  /// The milliseconds `at` is after `start`.
  fn millis(start: Instant, at: Instant) -> u128 {
    at.duration_since(start).as_millis()
  }

  /// The view files an event of `kind` on `paths` counts as changed.
  fn changed(kind: EventKind, paths: &[&str]) -> Vec<PathBuf> {
    let event = paths
      .iter()
      .fold(Event::new(kind), |event, path| event.add_path(PathBuf::from(path)));
    changed_views(event).collect()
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
    assert_eq!(debounce.take_due(start + Duration::from_millis(179)), Vec::<PathBuf>::new());
    assert_eq!(debounce.take_due(start + Duration::from_millis(180)), [file]);
    assert_eq!(debounce.next_due(), None);
    assert_eq!(debounce.take_due(start + Duration::from_millis(500)), Vec::<PathBuf>::new());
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
    assert_eq!(debounce.take_due(start + Duration::from_millis(100)), [card]);
    assert_eq!(debounce.next_due().map(|due| millis(start, due)), Some(190));
    assert_eq!(debounce.take_due(start + Duration::from_millis(190)), [list]);
  }

  // Files due together come out in path order, whatever order they changed in.
  #[test]
  fn files_due_together_come_in_path_order() {
    let start = Instant::now();
    let files: Vec<PathBuf> = (0..8).map(|index| PathBuf::from(format!("views/{index}.xaml"))).collect();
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
  // a kind and macOS's renames, whose side it doesn't say; other files, removals, renames away and
  // metadata changes don't.
  #[test]
  fn only_written_view_files_count() {
    let write = EventKind::Modify(ModifyKind::Data(DataChange::Content));
    let one = [PathBuf::from("a.xaml")];

    assert_eq!(changed(EventKind::Modify(ModifyKind::Any), &["a.xaml", "b.rs"]), one);
    assert_eq!(changed(EventKind::Modify(ModifyKind::Other), &["a.xaml", "b.rs"]), one);
    assert_eq!(
      changed(EventKind::Modify(ModifyKind::Name(RenameMode::Any)), &["a.xaml", "b.rs"]),
      one
    );

    assert_eq!(
      changed(EventKind::Create(CreateKind::File), &["a.xaml"]),
      [PathBuf::from("a.xaml")]
    );
    assert_eq!(changed(write, &["a.xaml", "a.xaml~", "b.rs"]), [PathBuf::from("a.xaml")]);
    assert_eq!(
      changed(EventKind::Modify(ModifyKind::Name(RenameMode::To)), &["a.xaml"]),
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
      changed(EventKind::Modify(ModifyKind::Name(RenameMode::From)), &["a.xaml"]),
      Vec::<PathBuf>::new()
    );
    assert_eq!(
      changed(EventKind::Remove(RemoveKind::File), &["a.xaml"]),
      Vec::<PathBuf>::new()
    );
    assert_eq!(
      changed(EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any)), &["a.xaml"]),
      Vec::<PathBuf>::new()
    );
  }

  // Each step that keeps hot reload from starting names itself, and its cause is the source.
  #[test]
  fn a_start_error_names_its_step_and_keeps_its_cause() {
    let errors = [
      StartError::Loader(RegistryError { duplicates: Vec::new() }),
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
    assert!(errors.iter().all(|error| std::error::Error::source(error).is_some()));
  }
}
