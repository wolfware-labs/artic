// `artic::xaml::HotReload` from an app's side: each save of a view file under the watched folder
// loads it again on the UI thread, once per burst of writes. A code type's `create` builds from the
// file that names it, which needs a code type, so the fixture app's `tests/hot_reload.rs` tests it.
//
// The dispatcher takes one wake hook at a time, process-wide, and a started runner holds it, so
// this file runs as a process of its own, and its tests that run one or install a hook take their
// `wake_turn` first. Hot reload runs in debug builds only, so the file builds in them alone;
// `xaml_hot_reload_release.rs` checks release builds.

#![cfg(all(feature = "xaml-hot-reload", debug_assertions))]

mod common;

use artic::App;
use artic::controls::Border;
use artic::core::dispatcher::{Dispatcher, WakeHook};
use artic::core::testing::{rerun, run_child, wake_turn};
use artic::core::tree::{Handle, UiTree};
use artic::element::Application;
use artic::layout::geometry::Thickness;
use artic::render::TargetKind;
use artic::xaml::testing::{
    self, capture_logs, logged, reload_due, report_due, reported_path, watched_folder,
};
use artic::xaml::{HotReload, Reload, namespaces};
use artic_platform::{AppHandler, Host, Runner, Waker};
use artic_test::doubles::{Blank, Idle};
use log::Level;
use notify::event::{CreateKind, DataChange, Event, EventKind, Flag, ModifyKind};
use pretty_assertions::assert_eq;
use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// How long a test waits for a reload before it gives up.
const DEADLINE: Duration = Duration::from_secs(2);

/// How long a test waits after a reload for one it doesn't expect, three times the debounce
/// interval.
const QUIET: Duration = testing::INTERVAL.saturating_mul(3);

/// A card with a padding of `padding`.
fn card(padding: u32) -> String {
    format!(r#"<Border xmlns="https://artic.rs/ui" Padding="{padding}"/>"#)
}

/// A temporary folder holding `views/`, with the file `name` in each of them written as `text`, in
/// the subfolders `name` names.
fn folder(files: &[(&str, &str)]) -> (TempDir, PathBuf) {
    let root = tempfile::tempdir().expect("a temporary folder");
    let views = root.path().join("views");
    std::fs::create_dir(&views).expect("the views folder");
    for (name, text) in files {
        let file = root.path().join(name);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("the view's folder");
        std::fs::write(file, text).expect("a view file");
    }
    (root, views)
}

/// What one reload reported: the file's name, the root's padding or the rendered problems, and the
/// tree's node count when it arrived.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    file: String,
    result: Result<Thickness, String>,
    nodes: usize,
}

impl Seen {
    /// The reload `reload`, which arrived with `tree`.
    fn new(tree: &UiTree, reload: &Reload) -> Seen {
        let file = reload
            .file
            .file_name()
            .expect("a file name")
            .to_string_lossy()
            .into_owned();
        let result = match &reload.result {
            Ok(view) => Ok(tree
                .get_as::<Border>(view.root)
                .expect("a border at the root")
                .padding
                .get()),
            Err(diagnostics) => Err(diagnostics.render(&reload.sources)),
        };
        Seen {
            file,
            result,
            nodes: tree.len(),
        }
    }
}

/// Fails, showing every line the current thread logged, unless one of them is a warning that starts
/// with `start`.
fn assert_warned(start: &str) {
    let lines = logged();
    assert!(
        lines
            .iter()
            .any(|(level, line)| *level == Level::Warn && line.starts_with(start)),
        "{lines:?}"
    );
}

// A folder that can't be watched, here one that doesn't exist, turns hot reload off with a warning
// that names it and the step that failed.
#[test]
fn a_folder_that_cannot_be_watched_warns() {
    capture_logs();
    let (root, _views) = folder(&[]);
    let missing = root.path().join("missing");
    HotReload::start(namespaces(), Some(&missing), |_, _| panic!("nothing loads"));

    assert_warned(&format!(
        "view hot reload is off for {}: the folder can't be watched: ",
        missing.display()
    ));
}

/// What the watcher thread handed on: a view due, or a request to watch the folder again.
#[derive(Debug, PartialEq)]
enum Posted {
    Due(PathBuf),
    Rewatch,
}

// The watcher thread hands on a changed view once it's due, however many changes to it it reads at
// once, and posts no task that watches the folder again, warns of an error the watcher reports,
// since changes may have been missed, and returns, within the deadline, once the watcher's side of
// the channel is gone.
#[test]
fn the_watcher_thread_posts_due_views_warns_of_errors_and_ends_with_its_watcher() {
    capture_logs();
    let (sender, events) = mpsc::channel();
    let changes = [
        EventKind::Create(CreateKind::File),
        EventKind::Modify(ModifyKind::Data(DataChange::Content)),
        EventKind::Modify(ModifyKind::Data(DataChange::Content)),
    ];
    for kind in changes {
        sender
            .send(Ok(Event::new(kind).add_path(PathBuf::from("views/a.xaml"))))
            .expect("the watcher thread's channel");
    }
    sender
        .send(Err(notify::Error::generic("lost")))
        .expect("the watcher thread's channel");
    let (post, posted) = mpsc::channel();
    let (done, returned) = mpsc::channel();
    thread::spawn(move || {
        testing::watch(
            Path::new("views"),
            &events,
            |file| {
                let _ = post.send(Posted::Due(file));
            },
            || {
                let _ = post.send(Posted::Rewatch);
            },
        );
        let _ = done.send(logged());
    });

    let first = posted
        .recv_timeout(DEADLINE)
        .expect("the view is posted once it's due");
    drop(sender);
    let lines = returned
        .recv_timeout(DEADLINE)
        .expect("the watcher thread returns once its watcher is gone");
    let posted: Vec<Posted> = [first].into_iter().chain(posted.try_iter()).collect();
    assert_eq!(posted, [Posted::Due(PathBuf::from("views/a.xaml"))]);
    assert!(
        lines.contains(&(
            Level::Warn,
            "view hot reload may have missed changes in views: the watcher failed: lost".to_owned()
        )),
        "{lines:?}"
    );
}

// A folder made in the folder is scanned once it's due, not when the watcher names it: a view
// written into it after the watcher thread read the folder's event, before the watcher could name
// the view, is posted once due.
#[test]
fn a_view_written_into_a_new_folder_before_it_is_due_is_posted() {
    let (_root, views) = folder(&[]);
    let watched = watched_folder(&views);
    let cards = watched.join("cards");
    std::fs::create_dir(&cards).expect("a new folder");
    let (sender, events) = mpsc::sync_channel(0);
    let (post, posted) = mpsc::channel();
    let scanned = watched.clone();
    thread::spawn(move || {
        testing::watch(
            &scanned,
            &events,
            |file| {
                let _ = post.send(file);
            },
            || {},
        );
    });
    sender
        .send(Ok(
            Event::new(EventKind::Create(CreateKind::Folder)).add_path(cards.clone())
        ))
        .expect("the watcher thread's channel");
    sender
        .send(Ok(Event::new(EventKind::Other)))
        .expect("the watcher thread reads the next event once it has handled the folder's");
    std::fs::write(cards.join("a.xaml"), card(1)).expect("a view file");

    let first = posted
        .recv_timeout(DEADLINE)
        .expect("the view is posted once the folder is due");
    drop(sender);
    let posted: Vec<PathBuf> = [first].into_iter().chain(posted.iter()).collect();
    assert_eq!(posted, [cards.join("a.xaml")]);
}

// A view written into a new folder and named by the watcher on its own, after the folder, waits
// under its own path: the folder, due first, leaves it out, and it's posted once, when its own
// entry is due. It skips when the view's event comes after the folder is already due, as on a
// loaded machine.
#[test]
fn a_view_named_on_its_own_in_a_new_folder_is_posted_once() {
    let (_root, views) = folder(&[]);
    let watched = watched_folder(&views);
    let cards = watched.join("cards");
    let view = cards.join("a.xaml");
    std::fs::create_dir(&cards).expect("a new folder");
    let (sender, events) = mpsc::sync_channel(0);
    let (post, posted) = mpsc::channel();
    let scanned = watched.clone();
    thread::spawn(move || {
        testing::watch(
            &scanned,
            &events,
            |file| {
                let _ = post.send(file);
            },
            || {},
        );
    });
    let folder_sent = Instant::now();
    sender
        .send(Ok(
            Event::new(EventKind::Create(CreateKind::Folder)).add_path(cards)
        ))
        .expect("the watcher thread's channel");
    std::fs::write(&view, card(1)).expect("a view file");
    thread::sleep(Duration::from_millis(20));
    sender
        .send(Ok(
            Event::new(EventKind::Create(CreateKind::File)).add_path(view.clone())
        ))
        .expect("the watcher thread's channel");
    if folder_sent.elapsed() >= testing::INTERVAL {
        eprintln!(
            "skipped: the view's event came after the folder was due, as on a loaded machine"
        );
        return;
    }

    let first = posted
        .recv_timeout(DEADLINE)
        .expect("the view is posted once it's due");
    let posted: Vec<PathBuf> = [first]
        .into_iter()
        .chain(posted.recv_timeout(QUIET).ok())
        .collect();
    drop(sender);
    assert_eq!(posted, [view]);
}

// When the watcher asks for a rescan, as once its queue overflowed and it lost events, the watcher
// thread asks for the folder to be watched again, at once, then hands on every view under the
// folder, and each loads once.
#[test]
fn a_rescan_watches_the_folder_again_and_reloads_every_view_under_it() {
    let (_root, views) = folder(&[
        ("views/a.xaml", &card(1)),
        ("views/notes.txt", ""),
        ("views/sub/b.xaml", &card(2)),
    ]);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&heard);
    HotReload::start(namespaces(), Some(&views), move |tree, reload| {
        recorded.borrow_mut().push(Seen::new(tree, &reload).file);
    });
    let watched = watched_folder(&views);
    let (sender, events) = mpsc::channel();
    sender
        .send(Ok(Event::new(EventKind::Other).set_flag(Flag::Rescan)))
        .expect("the watcher thread's channel");
    let (post, posted) = mpsc::channel();
    let scanned = watched.clone();
    thread::spawn(move || {
        testing::watch(
            &scanned,
            &events,
            |file| {
                let _ = post.send(Posted::Due(file));
            },
            || {
                let _ = post.send(Posted::Rewatch);
            },
        );
    });

    let first = posted
        .recv_timeout(DEADLINE)
        .expect("the rescan's tasks are posted");
    let due = posted
        .recv_timeout(DEADLINE)
        .expect("the views are posted once they're due");
    drop(sender);
    let posted: Vec<Posted> = [first, due].into_iter().chain(posted.iter()).collect();
    assert_eq!(
        posted,
        [
            Posted::Rewatch,
            Posted::Due(watched.join("a.xaml")),
            Posted::Due(watched.join("sub/b.xaml"))
        ]
    );
    for posted in posted {
        if let Posted::Due(file) = posted {
            report_due(file);
        }
    }
    reload_due(&mut UiTree::new());

    assert_eq!(*heard.borrow(), ["a.xaml", "b.xaml"]);
}

/// A host with no windows whose loop calls `woken` each time the waker runs, as `script` asks.
struct Watching {
    script: Box<dyn FnOnce(&mut Loop<'_>)>,
}

/// The loop a script drives: the app, and the wakes its waker sent.
struct Loop<'a> {
    app: &'a mut dyn AppHandler,
    woken: Receiver<()>,
}

impl Loop<'_> {
    /// Calls the app's `woken` for each wake until `done` holds or `limit` has passed.
    fn run_until(&mut self, limit: Duration, done: impl Fn() -> bool) {
        let deadline = Instant::now() + limit;
        while !done() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            if self.woken.recv_timeout(left).is_ok() {
                self.app.woken(&mut Idle);
            }
        }
    }
}

impl Host for Watching {
    type Error = Infallible;

    fn targets(&self) -> TargetKind {
        TargetKind::Pixels
    }

    fn run(self, mut app: impl AppHandler + 'static) -> Result<(), Infallible> {
        let (wake, woken) = mpsc::channel();
        app.started(
            &mut Idle,
            Waker::new(move || {
                let _ = wake.send(());
            }),
        );
        (self.script)(&mut Loop {
            app: &mut app,
            woken,
        });
        Ok(())
    }
}

/// Runs an app that watches `views`, with `on_reload` and `script` driving the loop.
fn run_watching(
    views: &Path,
    on_reload: impl FnMut(&mut UiTree, &Reload) + 'static,
    script: impl FnOnce(&mut Loop<'_>, &RefCell<Vec<Seen>>) + 'static,
) {
    let _turn = wake_turn();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let reported = Rc::clone(&seen);
    let mut on_reload = on_reload;
    let watched = views.to_path_buf();
    let app = App::new(move |tree| {
        HotReload::start(namespaces(), Some(&watched), move |tree, reload| {
            on_reload(tree, &reload);
            reported.borrow_mut().push(Seen::new(tree, &reload));
        });
        Application::new().build(tree)
    });
    let host = Watching {
        script: Box::new(move |main| script(main, &seen)),
    };
    artic::run(host, Blank, app).expect("the run ends");
}

/// Saves `file` as `text` the way editors do: writes a file beside it that isn't a view, then
/// renames it over `file`. A plain write truncates the file first, which the watcher can report
/// apart from the write, and the view then loads empty.
fn save(file: &Path, text: &str) {
    let mut saving = file.as_os_str().to_owned();
    saving.push(".saving");
    std::fs::write(&saving, text).expect("the view's new text");
    std::fs::rename(&saving, file).expect("the view saved");
}

/// Writes `file` as `text` in place, as some editors save: truncates it, then writes the text.
fn write_in_place(file: &Path, text: &str) {
    std::fs::write(file, text).expect("the view's new text");
}

/// Writes `file` as `text` with `write` `times` times, 10 ms apart.
fn write_rapidly(file: &Path, text: &str, times: usize, write: fn(&Path, &str)) {
    for _ in 0..times {
        write(file, text);
        thread::sleep(Duration::from_millis(10));
    }
}

/// Writes a view five times in a burst with `write` while the UI thread's loop runs, and checks
/// that each reload is of that view and the last one has what was written last.
fn reloads_what_was_written_last(write: fn(&Path, &str)) {
    let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
    let card_file = views.join("card.xaml");

    run_watching(
        &views,
        |_, _| {},
        move |main, seen| {
            let writer = thread::spawn(move || {
                for padding in 1..=5 {
                    write_rapidly(&card_file, &card(padding), 1, write);
                }
            });
            let last = Ok(Thickness::uniform(5.0));
            main.run_until(DEADLINE, || {
                seen.borrow().last().is_some_and(|seen| seen.result == last)
            });
            writer.join().expect("the writes");
            main.run_until(QUIET, || false);

            let seen = seen.borrow();
            assert!(seen.iter().all(|seen| seen.file == "card.xaml"), "{seen:?}");
            assert_eq!(
                seen.last().map(|seen| &seen.result),
                Some(&last),
                "{seen:?}"
            );
        },
    );
}

// Five saves in a burst, made while the UI thread's loop runs, load the view on the UI thread, the
// last time with what was written last, however the watcher splits the writes into bursts.
#[test]
fn a_burst_of_writes_reloads_what_was_written_last() {
    reloads_what_was_written_last(save);
}

// Five writes in place in a burst, as some editors save, load the view, the last time with what was
// written last, however the watcher splits each truncation and its write.
#[test]
fn a_burst_of_in_place_writes_reloads_what_was_written_last() {
    reloads_what_was_written_last(write_in_place);
}

/// Whether `seen` reports the problems of `text`, rendered against its own source.
fn reports(seen: &Seen, text: &str) -> bool {
    seen.result
        .as_ref()
        .is_err_and(|problems| problems.contains(text))
}

// A broken save, and one with a value its property refuses, each report their problems with their
// own sources and leave no node in the tree, however the watcher splits each save's writes into
// bursts.
#[test]
fn a_failed_reload_reports_and_frees_its_nodes() {
    let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
    let card_file = views.join("card.xaml");
    let [broken, wide] = ["expected one root element", "invalid Thickness 'wide'"];

    run_watching(
        &views,
        |_, _| {},
        move |main, seen| {
            write_rapidly(&card_file, "<Border", 3, save);
            main.run_until(DEADLINE, || !seen.borrow().is_empty());
            write_rapidly(
                &card_file,
                r#"<Border xmlns="https://artic.rs/ui" Padding="wide"/>"#,
                3,
                save,
            );
            main.run_until(DEADLINE, || {
                seen.borrow().last().is_some_and(|last| reports(last, wide))
            });
            main.run_until(QUIET, || false);

            let seen = seen.borrow();
            assert!(
                seen.first().is_some_and(|first| reports(first, broken)),
                "{seen:?}"
            );
            assert!(
                seen.last().is_some_and(|last| reports(last, wide)),
                "{seen:?}"
            );
            assert!(
                seen.iter().all(|seen| reports(seen, "card.xaml:1:")),
                "{seen:?}"
            );
            assert!(
                seen.iter().all(|seen| seen.nodes == 1),
                "the application alone: {seen:?}"
            );
        },
    );
}

/// Whether `text` is a duration as `Debug` prints one, such as `1.25ms` or `830ns`.
fn is_duration(text: &str) -> bool {
    ["ns", "\u{b5}s", "ms", "s"]
        .iter()
        .find_map(|unit| text.strip_suffix(unit))
        .is_some_and(|number| number.parse::<f64>().is_ok())
}

// Each load is logged at debug level: a view that loads with its file and the time it took, and a
// view that fails with its file, its problem count and the time it took.
#[test]
fn loads_are_logged_with_their_file_count_and_time() {
    capture_logs();
    let (_root, views) = folder(&[
        ("views/card.xaml", &card(8)),
        ("views/broken.xaml", "<Border"),
    ]);
    let problems = Rc::new(Cell::new(None));
    let reported = Rc::clone(&problems);
    let mut tree = UiTree::new();
    HotReload::start(namespaces(), Some(&views), move |_, reload| {
        reported.set(reload.result.err().map(|diagnostics| diagnostics.len()));
    });
    let [card, broken] = ["card.xaml", "broken.xaml"].map(|name| reported_path(&views, name));

    report_due(card.clone());
    reload_due(&mut tree);
    report_due(broken.clone());
    reload_due(&mut tree);

    let [card, broken] = [card, broken].map(|file| file.display().to_string());
    let lines = logged();
    let watching = format!("watching views in {}", watched_folder(&views).display());
    assert!(lines.contains(&(Level::Debug, watching)), "{lines:?}");
    let loaded: Vec<&str> = lines
        .iter()
        .filter(|(level, _)| *level == Level::Debug)
        .filter_map(|(_, line)| line.strip_prefix(&format!("loaded {card} in ")))
        .collect();
    assert!(
        matches!(loaded.as_slice(), [time] if is_duration(time)),
        "{lines:?}"
    );
    let count = problems.get().expect("the broken view's problems");
    let failed: Vec<&str> = lines
        .iter()
        .filter(|(level, _)| *level == Level::Debug)
        .filter_map(|(_, line)| {
            line.strip_prefix(&format!("{broken} has {count} problems, found in "))
        })
        .collect();
    assert!(
        matches!(failed.as_slice(), [time] if is_duration(time)),
        "{lines:?}"
    );
}

// Starting with no views folder says why hot reload is off, at debug level.
#[test]
fn without_a_folder_start_logs_why() {
    capture_logs();

    HotReload::start(namespaces(), None::<&Path>, |_, _| {});

    assert_eq!(
        logged(),
        [(
            Level::Debug,
            "view hot reload is off: this is a release build, or no views folder was compiled"
                .to_owned()
        )]
    );
}

// A folder of views moved into the folder, here with a view in a subfolder and a file that isn't a
// view, loads every view under it once, as nothing saves them.
#[test]
fn a_folder_moved_in_reloads_every_view_under_it() {
    let (root, views) = folder(&[
        ("incoming/a.xaml", &card(1)),
        ("incoming/notes.txt", ""),
        ("incoming/sub/b.xaml", &card(2)),
    ]);
    let incoming = root.path().join("incoming");
    let moved = views.join("incoming");

    run_watching(
        &views,
        |_, _| {},
        move |main, seen| {
            std::fs::rename(&incoming, &moved).expect("the folder moved in");
            main.run_until(DEADLINE, || seen.borrow().len() == 2);
            main.run_until(QUIET, || false);

            let mut seen: Vec<(String, Result<Thickness, String>)> = seen
                .borrow()
                .iter()
                .map(|seen| (seen.file.clone(), seen.result.clone()))
                .collect();
            seen.sort_by(|a, b| a.0.cmp(&b.0));
            assert_eq!(
                seen,
                [
                    ("a.xaml".to_owned(), Ok(Thickness::uniform(1.0))),
                    ("b.xaml".to_owned(), Ok(Thickness::uniform(2.0)))
                ]
            );
        },
    );
}

// A file written and removed before it's due isn't loaded: no reload, and no read error.
#[test]
fn a_file_removed_before_it_is_due_is_not_loaded() {
    let (_root, views) = folder(&[]);
    let heard = start_counting(&views);
    let gone = reported_path(&views, "gone.xaml");
    std::fs::write(&gone, card(1)).expect("a view file");
    std::fs::remove_file(&gone).expect("the view file");

    report_due(gone);
    reload_due(&mut UiTree::new());

    assert_eq!(heard.get(), 0);
}

// A link in the folder to one of its subfolders isn't followed, as the view compiler doesn't follow
// one: removing the link leaves the subfolder watched, and a save in it reloads.
#[cfg(unix)]
#[test]
fn removing_a_link_to_a_subfolder_keeps_it_watched() {
    let (_root, views) = folder(&[]);
    let real = views.join("a");
    std::fs::create_dir(&real).expect("a subfolder");
    std::fs::write(real.join("card.xaml"), card(8)).expect("a view file");
    let link = views.join("b");
    std::os::unix::fs::symlink(&real, &link).expect("a link to the subfolder");

    run_watching(
        &views,
        |_, _| {},
        move |main, seen| {
            std::fs::remove_file(&link).expect("the link");
            thread::sleep(QUIET);
            save(&real.join("card.xaml"), &card(1));
            main.run_until(DEADLINE, || !seen.borrow().is_empty());

            let seen = seen.borrow();
            assert_eq!(seen.len(), 1, "{seen:?}");
            assert_eq!(seen[0].file, "card.xaml");
            assert_eq!(seen[0].result, Ok(Thickness::uniform(1.0)));
        },
    );
}

// A subfolder made where the watcher didn't watch it, here one it couldn't read when it was made,
// is watched once the folder is watched again, as after a rescan on Linux and Android, whose
// watcher watches folder by folder: a save in it then reloads.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn watching_the_folder_again_watches_a_subfolder_made_unseen() {
    let (_root, views) = folder(&[]);
    let sub = views.join("sub");

    run_watching(
        &views,
        |_, _| {},
        move |main, seen| {
            testing::make_unseen_subfolder(&sub);
            testing::report_rescan();
            reload_due(&mut UiTree::new());
            save(&sub.join("card.xaml"), &card(1));
            main.run_until(DEADLINE, || !seen.borrow().is_empty());

            let seen = seen.borrow();
            assert_eq!(seen.len(), 1, "{seen:?}");
            assert_eq!(seen[0].file, "card.xaml");
            assert_eq!(seen[0].result, Ok(Thickness::uniform(1.0)));
        },
    );
}

// A rescan on a folder that can't be watched again, here one removed since the start, wakes the UI
// thread, whose after-drain hook warns that changes may be missed, naming the folder and the step
// that failed. Only Linux and Android watch the folder again on a rescan.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn a_rescan_on_a_folder_that_cannot_be_watched_again_warns() {
    capture_logs();
    let (_root, views) = folder(&[]);
    HotReload::start(namespaces(), Some(&views), |_, _| panic!("nothing loads"));
    let watched = watched_folder(&views);
    std::fs::remove_dir(&views).expect("the views folder");

    testing::report_rescan();
    reload_due(&mut UiTree::new());

    assert_warned(&format!(
        "view hot reload may miss changes in {}: the folder can't be watched again: ",
        watched.display()
    ));
}

/// Starts hot reload on `views` on the current thread, with an `on_reload` that counts the reloads
/// it hears of in the cell returned.
fn start_counting(views: &Path) -> Rc<Cell<u32>> {
    let heard = Rc::new(Cell::new(0));
    let counted = Rc::clone(&heard);
    HotReload::start(namespaces(), Some(views), move |_, _| {
        counted.set(counted.get() + 1)
    });
    heard
}

// `testing::start` starts hot reload as `HotReload::start` does: a due view under its folder loads
// and is handed to its `on_reload`.
#[test]
fn testing_start_starts_hot_reload() {
    let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
    let heard = Rc::new(Cell::new(0));
    let counted = Rc::clone(&heard);
    testing::start(namespaces(), Some(&views), move |_, _| {
        counted.set(counted.get() + 1)
    });

    report_due(reported_path(&views, "card.xaml"));
    reload_due(&mut UiTree::new());

    assert_eq!(heard.get(), 1);
}

// A file the watcher thread reports due twice before the UI thread drains loads once.
#[test]
fn two_reports_before_a_drain_reload_once() {
    let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
    let heard = start_counting(&views);
    let card = reported_path(&views, "card.xaml");

    report_due(card.clone());
    report_due(card);
    reload_due(&mut UiTree::new());

    assert_eq!(heard.get(), 1);
}

// A path outside the service's folder, which its watcher doesn't report, isn't loaded.
#[test]
fn a_path_outside_the_folder_is_not_loaded() {
    let (_root, views) = folder(&[]);
    let (_other_root, other) = folder(&[("views/card.xaml", &card(8))]);
    let heard = start_counting(&views);

    report_due(reported_path(&other, "card.xaml"));
    reload_due(&mut UiTree::new());

    assert_eq!(heard.get(), 0);
}

// An `on_reload` that restarts hot reload leaves the new service with its own callback, which gets
// the next reload.
#[test]
fn on_reload_may_restart_with_a_new_callback() {
    let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
    let card_file = views.join("card.xaml");
    let restart = views.clone();
    let restarted = Rc::new(RefCell::new(Vec::new()));
    let into_restarted = Rc::clone(&restarted);
    let first = Cell::new(true);

    run_watching(
        &views,
        move |_, _| {
            if first.replace(false) {
                let into = Rc::clone(&into_restarted);
                HotReload::start(namespaces(), Some(&restart), move |tree, reload| {
                    into.borrow_mut().push(Seen::new(tree, &reload));
                });
            }
        },
        move |main, seen| {
            write_rapidly(&card_file, &card(1), 1, save);
            main.run_until(DEADLINE, || !seen.borrow().is_empty());
            write_rapidly(&card_file, &card(2), 1, save);
            main.run_until(DEADLINE, || false);
            main.run_until(QUIET, || false);

            assert_eq!(seen.borrow().len(), 1);
        },
    );

    let restarted = restarted.borrow();
    assert_eq!(restarted.len(), 1, "{restarted:?}");
    assert_eq!(restarted[0].result, Ok(Thickness::uniform(2.0)));
}

/// Starts hot reload on a folder holding the views `a.xaml` and `b.xaml`, with an `on_reload` that
/// records each file it hears of and then calls `then` with the folder; reports both files due,
/// runs the runner's hook twice, and returns the files recorded.
fn reload_a_and_b_then(then: impl Fn(&Path) + 'static) -> Vec<String> {
    let (_root, views) = folder(&[("views/a.xaml", &card(1)), ("views/b.xaml", &card(2))]);
    let watched = views.clone();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&heard);
    HotReload::start(namespaces(), Some(&views), move |tree, reload| {
        recorded.borrow_mut().push(Seen::new(tree, &reload).file);
        then(&watched);
    });
    let mut tree = UiTree::new();

    report_due(reported_path(&views, "a.xaml"));
    report_due(reported_path(&views, "b.xaml"));
    reload_due(&mut tree);
    reload_due(&mut tree);

    heard.take()
}

// An `on_reload` that stops hot reload ends the reloads due with it: the next file isn't loaded.
#[test]
fn on_reload_may_stop_hot_reload() {
    let heard = reload_a_and_b_then(|_| {
        HotReload::start(namespaces(), None::<&Path>, |_, _| panic!("nothing loads"))
    });

    assert_eq!(heard, ["a.xaml"]);
}

// An `on_reload` that restarts hot reload while files are due ends the batch: the next file is
// neither loaded through the new service nor handed to the old callback.
#[test]
fn on_reload_restarting_hot_reload_ends_the_batch() {
    let heard = reload_a_and_b_then(|views| {
        HotReload::start(namespaces(), Some(views), |_, _| panic!("nothing loads"))
    });

    assert_eq!(heard, ["a.xaml"]);
}

// The registration `artic::run` makes, here through `testing::register`, makes the runner of an app
// that started hot reload its owner: the service runs until the runner drops, then a file reported
// due isn't loaded.
#[test]
fn a_registered_runner_ends_the_service_it_holds_when_dropped() {
    let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
    let heard = start_counting(&views);
    let card = reported_path(&views, "card.xaml");
    let runner = registered_runner();

    report_due(card.clone());
    reload_due(&mut UiTree::new());
    assert_eq!(heard.get(), 1);
    drop(runner);
    report_due(card);
    reload_due(&mut UiTree::new());

    assert_eq!(heard.get(), 1);
}

// A runner registered after the holder, for an app that started no hot reload, holds nothing: its
// drop leaves the service running, and the holder's drop still ends it.
#[test]
fn a_registered_runner_that_holds_nothing_leaves_the_service_when_dropped() {
    let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
    let heard = start_counting(&views);
    let card = reported_path(&views, "card.xaml");
    let holder = registered_runner();
    let unheld = registered_runner();

    drop(unheld);
    report_due(card.clone());
    reload_due(&mut UiTree::new());
    assert_eq!(
        heard.get(),
        1,
        "the runner that holds nothing ended the service"
    );
    drop(holder);
    report_due(card);
    reload_due(&mut UiTree::new());

    assert_eq!(heard.get(), 1, "the holder's drop didn't end the service");
}

/// Set in the child that `a_build_that_panics_after_starting_hot_reload_ends_it` runs.
const PANIC_CHILD: &str = "ARTIC_HOT_RELOAD_PANIC_CHILD";

// A build closure that starts hot reload and then panics ends the service as the panic leaves
// `run`: its watcher thread stops, a file reported due isn't loaded, and the next runner registered
// on the thread holds nothing, so its drop leaves a later service running. It runs alone in a
// child, since the watcher count is process-wide.
#[test]
fn a_build_that_panics_after_starting_hot_reload_ends_it() {
    if std::env::var_os(PANIC_CHILD).is_none() {
        run_child(&mut rerun(
            "a_build_that_panics_after_starting_hot_reload_ends_it",
            PANIC_CHILD,
        ));
        return;
    }
    let _turn = wake_turn();
    let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
    let card = reported_path(&views, "card.xaml");
    let watched = views.clone();
    let app = App::new(move |_| -> Handle<Application> {
        HotReload::start(namespaces(), Some(&watched), |_, _| panic!("nothing loads"));
        panic!("the build failed");
    });
    let host = Watching {
        script: Box::new(|_| panic!("the host started")),
    };

    let ran = panic::catch_unwind(AssertUnwindSafe(|| artic::run(host, Blank, app)));
    assert!(ran.is_err(), "the build didn't panic");
    assert!(
        common::reaches(0, testing::watchers),
        "the watcher thread still runs"
    );
    report_due(card.clone());
    reload_due(&mut UiTree::new());
    let later = registered_runner();
    let heard = start_counting(&views);
    drop(later);
    report_due(card);
    reload_due(&mut UiTree::new());

    assert_eq!(
        heard.get(),
        1,
        "the later runner ended the service started after it"
    );
}

/// Set in the children that `a_change_sent_before_a_restart_on_the_same_folder_is_not_reloaded`
/// and `a_burst_of_saves_wakes_the_ui_thread_once` run.
const WAKE_CHILD: &str = "ARTIC_HOT_RELOAD_WAKE_CHILD";

/// The wakes the hook [`count_wakes`] installs counted, in the process.
static WAKES: AtomicUsize = AtomicUsize::new(0);

/// How many wakes the hook [`count_wakes`] installs counted.
fn wakes() -> usize {
    WAKES.load(Ordering::Relaxed)
}

/// Whether the hook [`count_wakes`] installs counts a wake within [`DEADLINE`].
fn woken() -> bool {
    let deadline = Instant::now() + DEADLINE;
    while wakes() == 0 {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
}

/// Installs a wake hook that counts each wake in [`WAKES`], for a test run alone in a child.
fn count_wakes() -> WakeHook {
    Dispatcher::set_wake(|| {
        WAKES.fetch_add(1, Ordering::Relaxed);
    })
    .expect("no other wake hook is installed")
}

// A save the old service's watcher thread sent before hot reload restarted on the same folder goes
// with the old service: once the UI thread drains, the new service doesn't load the file, and the
// old callback doesn't hear of it either. It runs alone in a child, since the wake hook counts the
// posts of every test in the process.
#[test]
fn a_change_sent_before_a_restart_on_the_same_folder_is_not_reloaded() {
    if std::env::var_os(WAKE_CHILD).is_none() {
        run_child(&mut rerun(
            "a_change_sent_before_a_restart_on_the_same_folder_is_not_reloaded",
            WAKE_CHILD,
        ));
        return;
    }
    let _turn = wake_turn();
    let _hook = count_wakes();
    let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
    let old = start_counting(&views);
    save(&views.join("card.xaml"), &card(1));
    assert!(woken(), "the old watcher thread didn't wake the UI thread");

    let restarted = start_counting(&views);
    Dispatcher::run_pending();
    reload_due(&mut UiTree::new());

    assert_eq!([old.get(), restarted.get()], [0, 0]);
}

// A burst of saves to several views wakes the UI thread once: the watcher thread posts a wake only
// when nothing it sent waits for the UI thread, and the next drain loads every view it sent, each
// once. It runs alone in a child, since the wake hook counts the posts of every test in the
// process.
#[test]
fn a_burst_of_saves_wakes_the_ui_thread_once() {
    if std::env::var_os(WAKE_CHILD).is_none() {
        run_child(&mut rerun(
            "a_burst_of_saves_wakes_the_ui_thread_once",
            WAKE_CHILD,
        ));
        return;
    }
    let _turn = wake_turn();
    let _hook = count_wakes();
    let names = ["a.xaml", "b.xaml", "c.xaml"];
    let (_root, views) = folder(&[]);
    let heard = start_counting(&views);
    for name in names {
        save(&views.join(name), &card(1));
    }
    assert!(woken(), "the watcher thread didn't wake the UI thread");
    thread::sleep(QUIET);

    assert_eq!(wakes(), 1, "the burst woke the UI thread more than once");
    Dispatcher::run_pending();
    reload_due(&mut UiTree::new());
    assert_eq!(heard.get(), 3);
}

/// The runner of an app with one application and no windows, with hot reload's hook registered as
/// `artic::run` registers it, through `testing::register`.
fn registered_runner() -> Runner<Blank> {
    let mut tree = UiTree::new();
    let application = Application::new().build(&mut tree);
    let mut runner = Runner::new(
        tree,
        Blank,
        Box::new(artic_text::Engine::without_fonts()),
        application.id(),
    );
    testing::register(&mut runner);
    runner
}
