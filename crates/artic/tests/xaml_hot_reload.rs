// `artic::xaml::HotReload` from an app's side: views under the watched folder build from their
// files at startup, and each save of one loads it again on the UI thread, once per burst of writes.
//
// The dispatcher's posted queue belongs to the last thread that started a runner, so this file runs
// as a process of its own, and its tests that run one take `RUNNER` first. Hot reload runs in debug
// builds only, so the file builds in them alone; `xaml_hot_reload_release.rs` checks release builds.

#![cfg(all(feature = "xaml-hot-reload", debug_assertions))]

mod common;

use artic::App;
use artic::controls::Border;
use artic::core::tree::{Handle, UiTree};
use artic::element::Application;
use artic::layout::geometry::Thickness;
use artic::render::TargetKind;
use artic::xaml::{HotReload, Reload, namespaces, testing};
use artic_platform::{AppHandler, Host, Waker};
use common::{Blank, Idle, padding};
use log::{Level, LevelFilter, Log, Metadata, Record};
use notify::event::{CreateKind, Event, EventKind};
use pretty_assertions::assert_eq;
use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Mutex, Once, PoisonError};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// Held by each test that runs a runner, since the last one started owns the posted queue.
static RUNNER: Mutex<()> = Mutex::new(());

/// How long a test waits for a reload before it gives up.
const DEADLINE: Duration = Duration::from_secs(2);

/// How long a test waits after a reload for one it doesn't expect, three times the debounce
/// interval.
const QUIET: Duration = Duration::from_millis(300);

thread_local! {
  /// How many views this thread built through their compiled `build`.
  static COMPILED: Cell<usize> = const { Cell::new(0) };
}

/// A card with a padding of `padding`.
fn card(padding: u32) -> String {
  format!(r#"<Border xmlns="https://artic.rs/ui" Padding="{padding}"/>"#)
}

/// A card's compiled view: a border with no padding, counted in `COMPILED`.
fn compiled_card(tree: &mut UiTree) -> Handle<Border> {
  COMPILED.with(|count| count.set(count.get() + 1));
  tree.alloc_typed(Border::default())
}

/// The views this thread built through their compiled `build`.
fn compiled() -> usize {
  COMPILED.with(Cell::get)
}

/// Builds the view of `file` as a code type's generated `create` does, with the compiled card as
/// its `build`.
fn create_card(tree: &mut UiTree, file: &Path) -> Handle<Border> {
  artic::__private::create_view(tree, file.to_str().expect("a UTF-8 path"), compiled_card)
}

/// A temporary folder holding `views/`, with the file `name` in each of them written as `text`.
fn folder(files: &[(&str, &str)]) -> (TempDir, PathBuf) {
  let root = tempfile::tempdir().expect("a temporary folder");
  let views = root.path().join("views");
  std::fs::create_dir(&views).expect("the views folder");
  for (name, text) in files {
    std::fs::write(root.path().join(name), text).expect("a view file");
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
    let file = reload.file.file_name().expect("a file name").to_string_lossy().into_owned();
    let result = match &reload.result {
      Ok(view) => Ok(tree.get_as::<Border>(view.root).expect("a border at the root").padding.get()),
      Err(diagnostics) => Err(diagnostics.render(&reload.sources)),
    };
    Seen {
      file,
      result,
      nodes: tree.len(),
    }
  }
}

// A view under the watched folder builds from its file, and one outside it through its compiled
// `build`.
#[test]
fn only_views_under_the_watched_folder_build_from_their_files() {
  let (root, views) = folder(&[("views/inside.xaml", &card(8)), ("outside.xaml", &card(8))]);
  let mut tree = UiTree::new();
  HotReload::start(namespaces(), Some(&views), |_, _| panic!("no view fails"));

  let outside = create_card(&mut tree, &root.path().join("outside.xaml"));
  assert_eq!(compiled(), 1);
  assert_eq!(padding(&tree, outside), Thickness::default());

  let inside = create_card(&mut tree, &views.join("inside.xaml"));
  assert_eq!(compiled(), 1);
  assert_eq!(padding(&tree, inside), Thickness::uniform(8.0));
}

// With hot reload, the facade's `view_file!` gives a view's path under the crate's folder, in place
// of artic-element's empty one, so `create` can find the file.
#[test]
fn view_file_is_under_the_crate_folder() {
  assert_eq!(
    Path::new(artic::__private::view_file!("src/views/card.ui")),
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/views/card.ui")
  );
}

// Without a views folder, as in an app whose build script compiles none, every view builds through
// its compiled `build`.
#[test]
fn without_a_folder_views_build_compiled() {
  let (_root, views) = folder(&[("views/inside.xaml", &card(8))]);
  let mut tree = UiTree::new();
  HotReload::start(namespaces(), None::<&Path>, |_, _| panic!("nothing loads"));

  create_card(&mut tree, &views.join("inside.xaml"));

  assert_eq!(compiled(), 1);
}

// A view that fails at startup, broken or with another type at its root than its code type, is
// reported to `on_reload` and built through its compiled `build`, leaving none of its own nodes.
#[test]
fn a_view_that_fails_at_startup_builds_compiled() {
  let stack_panel = r#"<StackPanel xmlns="https://artic.rs/ui"/>"#;
  let (_root, views) = folder(&[("views/broken.xaml", "<Border"), ("views/panel.xaml", stack_panel)]);
  let seen = Rc::new(RefCell::new(Vec::new()));
  let reported = Rc::clone(&seen);
  let mut tree = UiTree::new();
  HotReload::start(namespaces(), Some(&views), move |tree, reload| {
    reported.borrow_mut().push(Seen::new(tree, &reload));
  });

  create_card(&mut tree, &views.join("broken.xaml"));
  create_card(&mut tree, &views.join("panel.xaml"));

  assert_eq!(compiled(), 2);
  assert_eq!(tree.len(), 2);
  let seen = seen.take();
  assert_eq!(
    seen
      .iter()
      .map(|seen| (seen.file.as_str(), seen.result.is_err()))
      .collect::<Vec<_>>(),
    [("broken.xaml", true), ("panel.xaml", true)]
  );
  assert!(seen[0].result.as_ref().unwrap_err().contains("broken.xaml:1:"), "{seen:?}");
  assert!(seen[1].result.as_ref().unwrap_err().contains("panel.xaml:1:1"), "{seen:?}");
}

/// Starts hot reload on `views` and builds the view `missing.xaml` under it, which doesn't exist;
/// asserts it's reported with the read error and built through its compiled `build`.
fn assert_missing_view_reported(views: &Path) {
  let seen = Rc::new(RefCell::new(Vec::new()));
  let reported = Rc::clone(&seen);
  let mut tree = UiTree::new();
  HotReload::start(namespaces(), Some(views), move |tree, reload| {
    reported.borrow_mut().push(Seen::new(tree, &reload));
  });

  create_card(&mut tree, &views.join("missing.xaml"));

  assert_eq!(compiled(), 1);
  let seen = seen.take();
  assert!(
    matches!(seen.as_slice(), [Seen { file, result: Err(problem), .. }]
      if file == "missing.xaml" && problem.contains("the view can't be read")),
    "{seen:?}"
  );
}

// A watched view whose file can't be read at startup, here one that doesn't exist, is reported to
// `on_reload` with the read error and built through its compiled `build`.
#[test]
fn an_unreadable_view_at_startup_builds_compiled() {
  let (_root, views) = folder(&[]);

  assert_missing_view_reported(&views);
}

// A missing view is reported when the folder is reached through a link, as macOS's `/var` and
// Windows' paths without a `\\?\` prefix reach it: its path isn't the canonical one the watched
// folder is kept as.
#[cfg(unix)]
#[test]
fn an_unreadable_view_under_a_linked_folder_builds_compiled() {
  let (root, _views) = folder(&[]);
  let link = root.path().join("link");
  std::os::unix::fs::symlink(root.path(), &link).expect("a link to the folder");

  assert_missing_view_reported(&link.join("views"));
}

// A folder that can't be watched, here one that doesn't exist, turns hot reload off with a warning
// that names it and the step that failed, and its views build through their compiled `build`.
#[test]
fn a_folder_that_cannot_be_watched_warns_and_builds_compiled() {
  capture_logs();
  let (root, _views) = folder(&[]);
  let missing = root.path().join("missing");
  let mut tree = UiTree::new();
  HotReload::start(namespaces(), Some(&missing), |_, _| panic!("nothing loads"));

  create_card(&mut tree, &missing.join("card.xaml"));

  assert_eq!(compiled(), 1);
  let lines = logged();
  let off = format!(
    "view hot reload is off for {}: the folder can't be watched: ",
    missing.display()
  );
  assert!(
    lines
      .iter()
      .any(|(level, line)| *level == Level::Warn && line.starts_with(&off)),
    "{lines:?}"
  );
}

// The watcher thread hands on each changed view once it's due, logs an error the watcher reports,
// and returns, within the deadline, once the watcher's side of the channel is gone.
#[test]
fn the_watcher_thread_posts_due_views_logs_errors_and_ends_with_its_watcher() {
  capture_logs();
  let (sender, events) = mpsc::channel();
  let feeder = thread::spawn(move || {
    sender
      .send(Ok(
        Event::new(EventKind::Create(CreateKind::File)).add_path(PathBuf::from("views/a.xaml")),
      ))
      .expect("the watcher thread listens");
    sender
      .send(Err(notify::Error::generic("lost")))
      .expect("the watcher thread listens");
    thread::sleep(QUIET);
  });
  let (done, returned) = mpsc::channel();
  thread::spawn(move || {
    let mut posted = Vec::new();
    testing::watch(&events, |file| posted.push(file));
    let _ = done.send((posted, logged()));
  });

  let (posted, lines) = returned
    .recv_timeout(DEADLINE)
    .expect("the watcher thread returns once its watcher is gone");
  feeder.join().expect("the events");
  assert_eq!(posted, [PathBuf::from("views/a.xaml")]);
  assert!(
    lines.contains(&(Level::Debug, "watching views failed: lost".to_owned())),
    "{lines:?}"
  );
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
    (self.script)(&mut Loop { app: &mut app, woken });
    Ok(())
  }
}

/// Runs an app that watches `views` and builds the card `views/card.xaml`, with `on_reload` and
/// `script` driving the loop; returns what `on_reload` saw.
fn run_watching(
  views: &Path,
  on_reload: impl FnMut(&mut UiTree, &Reload) + 'static,
  script: impl FnOnce(&mut Loop<'_>, &RefCell<Vec<Seen>>) + 'static,
) {
  let _runner = RUNNER.lock().unwrap_or_else(PoisonError::into_inner);
  let seen = Rc::new(RefCell::new(Vec::new()));
  let reported = Rc::clone(&seen);
  let mut on_reload = on_reload;
  let watched = views.to_path_buf();
  let app = App::new(move |tree| {
    HotReload::start(namespaces(), Some(&watched), move |tree, reload| {
      on_reload(tree, &reload);
      reported.borrow_mut().push(Seen::new(tree, &reload));
    });
    create_card(tree, &watched.join("card.xaml"));
    Application::new().build(tree)
  });
  let host = Watching {
    script: Box::new(move |main| script(main, &seen)),
  };
  artic::run(host, Blank, app).expect("the run ends");
}

/// Writes `text` to `file` `times` times, 10 ms apart.
fn write_rapidly(file: &Path, text: &str, times: usize) {
  for _ in 0..times {
    std::fs::write(file, text).expect("a view file");
    thread::sleep(Duration::from_millis(10));
  }
}

// Five writes in a burst, made while the UI thread's loop runs, load the view once, on the UI
// thread, with what was written last.
#[test]
fn a_burst_of_writes_reloads_once() {
  let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
  let card_file = views.join("card.xaml");

  run_watching(
    &views,
    |_, _| {},
    move |main, seen| {
      let writer = thread::spawn(move || {
        for padding in 1..=5 {
          write_rapidly(&card_file, &card(padding), 1);
        }
      });
      main.run_until(DEADLINE, || !seen.borrow().is_empty());
      writer.join().expect("the writes");
      main.run_until(QUIET, || false);

      let seen = seen.borrow();
      assert_eq!(seen.len(), 1, "{seen:?}");
      assert_eq!(seen[0].file, "card.xaml");
      assert_eq!(seen[0].result, Ok(Thickness::uniform(5.0)));
    },
  );
}

// A broken save, and one whose root is no longer the code type, each report their problems with
// their own sources and leave no node in the tree.
#[test]
fn a_failed_reload_reports_and_frees_its_nodes() {
  let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
  let card_file = views.join("card.xaml");

  run_watching(
    &views,
    |_, _| {},
    move |main, seen| {
      write_rapidly(&card_file, "<Border", 3);
      main.run_until(DEADLINE, || seen.borrow().len() == 1);
      write_rapidly(&card_file, r#"<StackPanel xmlns="https://artic.rs/ui"/>"#, 3);
      main.run_until(DEADLINE, || seen.borrow().len() == 2);
      main.run_until(QUIET, || false);

      let seen = seen.borrow();
      assert_eq!(seen.len(), 2, "{seen:?}");
      assert!(seen[0].result.as_ref().unwrap_err().contains("card.xaml:1:"), "{seen:?}");
      assert!(seen[1].result.as_ref().unwrap_err().contains("card.xaml:1:1"), "{seen:?}");
      assert_eq!(
        [seen[0].nodes, seen[1].nodes],
        [2, 2],
        "the application and the card loaded at startup"
      );
    },
  );
}

// `on_reload` may build a watched view itself: it loads from its file, with no reentrant borrow.
#[test]
fn on_reload_may_create_a_watched_view() {
  let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
  let card_file = views.join("card.xaml");
  let created = Rc::new(Cell::new(None));
  let created_in_reload = Rc::clone(&created);
  let file = card_file.clone();

  run_watching(
    &views,
    move |tree, _| {
      let handle = create_card(tree, &file);
      created_in_reload.set(Some(padding(tree, handle)));
    },
    move |main, seen| {
      write_rapidly(&card_file, &card(4), 1);
      main.run_until(DEADLINE, || !seen.borrow().is_empty());
    },
  );

  assert_eq!(created.get(), Some(Thickness::uniform(4.0)));
}

/// The log lines every thread wrote, each with its thread and level.
static LINES: Mutex<Vec<(ThreadId, Level, String)>> = Mutex::new(Vec::new());

/// A logger that keeps every line in `LINES`, installed once for this process.
struct Capture;

impl Log for Capture {
  fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
    true
  }

  fn log(&self, record: &Record<'_>) {
    let line = (thread::current().id(), record.level(), record.args().to_string());
    LINES.lock().unwrap_or_else(PoisonError::into_inner).push(line);
  }

  fn flush(&self) {}
}

/// Installs `Capture` as the process's logger, the first time it's called.
fn capture_logs() {
  static INSTALL: Once = Once::new();
  INSTALL.call_once(|| {
    log::set_logger(&Capture).expect("no other logger in this process");
    log::set_max_level(LevelFilter::Trace);
  });
}

/// The lines the current thread logged.
fn logged() -> Vec<(Level, String)> {
  let current = thread::current().id();
  LINES
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .iter()
    .filter(|(thread, _, _)| *thread == current)
    .map(|(_, level, line)| (*level, line.clone()))
    .collect()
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
  let (_root, views) = folder(&[("views/card.xaml", &card(8)), ("views/broken.xaml", "<Border")]);
  let problems = Rc::new(Cell::new(None));
  let reported = Rc::clone(&problems);
  let mut tree = UiTree::new();
  HotReload::start(namespaces(), Some(&views), move |_, reload| {
    reported.set(reload.result.err().map(|diagnostics| diagnostics.len()));
  });

  create_card(&mut tree, &views.join("card.xaml"));
  create_card(&mut tree, &views.join("broken.xaml"));

  let [card, broken] = ["card.xaml", "broken.xaml"].map(|name| {
    std::fs::canonicalize(views.join(name))
      .expect("a view file")
      .display()
      .to_string()
  });
  let lines = logged();
  let watching = format!(
    "watching views in {}",
    std::fs::canonicalize(&views).expect("the views folder").display()
  );
  assert!(lines.contains(&(Level::Debug, watching)), "{lines:?}");
  let loaded: Vec<&str> = lines
    .iter()
    .filter(|(level, _)| *level == Level::Debug)
    .filter_map(|(_, line)| line.strip_prefix(&format!("loaded {card} in ")))
    .collect();
  assert!(matches!(loaded.as_slice(), [time] if is_duration(time)), "{lines:?}");
  let count = problems.get().expect("the broken view's problems");
  let failed: Vec<&str> = lines
    .iter()
    .filter(|(level, _)| *level == Level::Debug)
    .filter_map(|(_, line)| line.strip_prefix(&format!("{broken} has {count} problems, found in ")))
    .collect();
  assert!(matches!(failed.as_slice(), [time] if is_duration(time)), "{lines:?}");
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
      "view hot reload is off: this is a release build, or no views folder was compiled".to_owned()
    )]
  );
}

// A file written and removed before it's due isn't loaded: no reload, and no read error.
#[test]
fn a_file_removed_before_it_is_due_is_not_loaded() {
  let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
  let gone = views.join("gone.xaml");

  run_watching(
    &views,
    |_, _| {},
    move |main, seen| {
      std::fs::write(&gone, card(1)).expect("a view file");
      std::fs::remove_file(&gone).expect("the view file");
      main.run_until(QUIET + QUIET, || false);

      assert_eq!(*seen.borrow(), []);
    },
  );
}

// Two saves the watcher posts before the UI thread drains mark the file due twice, and it loads
// once.
#[test]
fn two_marks_before_a_drain_reload_once() {
  let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
  let card_file = views.join("card.xaml");

  run_watching(
    &views,
    |_, _| {},
    move |main, seen| {
      std::fs::write(&card_file, card(1)).expect("a view file");
      thread::sleep(QUIET);
      std::fs::write(&card_file, card(2)).expect("a view file");
      thread::sleep(QUIET);
      main.run_until(DEADLINE, || !seen.borrow().is_empty());
      main.run_until(QUIET, || false);

      let seen = seen.borrow();
      assert_eq!(seen.len(), 1, "{seen:?}");
      assert_eq!(seen[0].result, Ok(Thickness::uniform(2.0)));
    },
  );
}

// A file the watcher posted before hot reload restarted on another folder isn't loaded by the new
// service, which doesn't watch it.
#[test]
fn a_mark_for_a_folder_no_longer_watched_is_ignored() {
  let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
  let (_other_root, other) = folder(&[]);
  let card_file = views.join("card.xaml");
  let restarted = Rc::new(Cell::new(0));
  let counted = Rc::clone(&restarted);

  run_watching(
    &views,
    |_, _| {},
    move |main, seen| {
      std::fs::write(&card_file, card(1)).expect("a view file");
      thread::sleep(QUIET);
      HotReload::start(namespaces(), Some(&other), move |_, _| counted.set(counted.get() + 1));
      main.run_until(QUIET + QUIET, || false);

      assert_eq!(*seen.borrow(), []);
    },
  );

  assert_eq!(restarted.get(), 0);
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
      write_rapidly(&card_file, &card(1), 1);
      main.run_until(DEADLINE, || !seen.borrow().is_empty());
      write_rapidly(&card_file, &card(2), 1);
      main.run_until(DEADLINE, || false);
      main.run_until(QUIET, || false);

      assert_eq!(seen.borrow().len(), 1);
    },
  );

  let restarted = restarted.borrow();
  assert_eq!(restarted.len(), 1, "{restarted:?}");
  assert_eq!(restarted[0].result, Ok(Thickness::uniform(2.0)));
}

// An `on_reload` that stops hot reload ends the reloads due with it: the next file isn't loaded.
#[test]
fn on_reload_may_stop_hot_reload() {
  let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
  let [first, second] = [views.join("a.xaml"), views.join("b.xaml")];

  run_watching(
    &views,
    |_, _| HotReload::start(namespaces(), None::<&Path>, |_, _| panic!("nothing loads")),
    move |main, seen| {
      std::fs::write(&first, card(1)).expect("a view file");
      std::fs::write(&second, card(2)).expect("a view file");
      thread::sleep(QUIET);
      main.run_until(QUIET + QUIET, || false);

      let seen = seen.borrow();
      assert_eq!(seen.iter().map(|seen| seen.file.as_str()).collect::<Vec<_>>(), ["a.xaml"]);
    },
  );
}

// An `on_reload` that restarts hot reload while files are due ends the batch: the next file is
// neither loaded through the new service nor handed to the old callback.
#[test]
fn on_reload_restarting_hot_reload_ends_the_batch() {
  let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
  let [first, second] = [views.join("a.xaml"), views.join("b.xaml")];
  let restart = views.clone();
  let restarted = Rc::new(RefCell::new(Vec::new()));
  let into_restarted = Rc::clone(&restarted);

  run_watching(
    &views,
    move |_, _| {
      let into = Rc::clone(&into_restarted);
      HotReload::start(namespaces(), Some(&restart), move |tree, reload| {
        into.borrow_mut().push(Seen::new(tree, &reload));
      });
    },
    move |main, seen| {
      std::fs::write(&first, card(1)).expect("a view file");
      std::fs::write(&second, card(2)).expect("a view file");
      thread::sleep(QUIET);
      main.run_until(QUIET + QUIET, || false);

      let seen = seen.borrow();
      assert_eq!(seen.iter().map(|seen| seen.file.as_str()).collect::<Vec<_>>(), ["a.xaml"]);
    },
  );

  assert_eq!(*restarted.borrow(), []);
}

// A watched view `on_reload` creates while it runs for a reload, whose file can't be read, is
// reported to it after it returns, not dropped.
#[test]
fn a_report_made_while_on_reload_runs_is_delivered_after_it_returns() {
  let (_root, views) = folder(&[("views/card.xaml", &card(8))]);
  let card_file = views.join("card.xaml");
  let missing = views.join("missing.xaml");
  let first = Cell::new(true);

  run_watching(
    &views,
    move |tree, _| {
      if first.replace(false) {
        create_card(tree, &missing);
      }
    },
    move |main, seen| {
      write_rapidly(&card_file, &card(4), 1);
      main.run_until(DEADLINE, || seen.borrow().len() == 2);
      main.run_until(QUIET, || false);

      let seen = seen.borrow();
      assert_eq!(
        seen.iter().map(|seen| seen.file.as_str()).collect::<Vec<_>>(),
        ["card.xaml", "missing.xaml"]
      );
    },
  );
}

// The same for a view built while `on_reload` runs for a report, as at startup: the nested report
// comes after the first returns, in order.
#[test]
fn a_report_made_while_on_reload_reports_is_delivered_after_it_returns() {
  let (_root, views) = folder(&[("views/broken.xaml", "<Border")]);
  let events = Rc::new(RefCell::new(Vec::new()));
  let logged = Rc::clone(&events);
  let missing = views.join("missing.xaml");
  let first = Cell::new(true);
  let mut tree = UiTree::new();
  HotReload::start(namespaces(), Some(&views), move |tree, reload| {
    let file = reload.file.file_name().expect("a file name").to_string_lossy().into_owned();
    logged.borrow_mut().push(format!("{file} in"));
    if first.replace(false) {
      create_card(tree, &missing);
    }
    logged.borrow_mut().push(format!("{file} out"));
  });

  create_card(&mut tree, &views.join("broken.xaml"));

  assert_eq!(
    *events.borrow(),
    ["broken.xaml in", "broken.xaml out", "missing.xaml in", "missing.xaml out"]
  );
}
