// `artic::xaml::HotReload` from an app's side: views under the watched folder build from their
// files at startup, and each save of one loads it again on the UI thread, once per burst of writes.
//
// The dispatcher's posted queue belongs to the last thread that started a runner, so this file runs
// as a process of its own, and its tests that run one take `RUNNER` first.

#![cfg(feature = "xaml-hot-reload")]

mod common;

use artic::App;
use artic::controls::Border;
use artic::core::tree::{Handle, UiTree};
use artic::element::Application;
use artic::layout::geometry::Thickness;
use artic::render::TargetKind;
use artic::xaml::{HotReload, Reload, namespaces};
use artic_platform::{AppHandler, Host, Waker};
use common::{Blank, Idle, padding};
use log::{Level, LevelFilter, Log, Metadata, Record};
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
      "view hot reload is off: the app's build script compiled no views folder".to_owned()
    )]
  );
}
