// What view hot reload costs the UI thread, with the service started on a temporary views folder:
//
// - `idle_settle`: the end of a host call in an app that runs hot reload with nothing due: the
//   runner's settle with the facade's after-drain hook, which finds the service's channel empty and
//   no file to load, as a wake a stopped service's watcher thread posted finds it.
// - `reload`: one reload: the card sent through the service's channel as its watcher thread sends
//   it, which posts a wake, through the `testing` feature's `report_due`, then a settle that runs
//   the wake, and whose after-drain hook takes the card from the channel, loads it, frees it, since
//   a card names no code type and swaps no view, and hands the result to `on_reload`.
// - `reload_unknown_code_type`: a card naming an unregistered code type, whose lookup problem
//   reaches `on_reload` after the problem with using a border as a code type root.
// - `reload_failed` and `reload_failed_capped`: save a card with 12 or 150 unknown properties
//   and settle the runner so its window shows the report.
// - `reload_failed_many_files`: save one of seven failing cards per settle, in rotation.
// - `reload_reported_twice`: the plain card sent twice before the settle, as two saves the
//   watcher thread sends before the UI thread drains, so the second posts no wake and the hook
//   loads the card once and maps the second path to it.
// - `reload_rescanned`: the same for every view of a folder of 100 cards, sent before one settle,
//   as after a rescan: the first send posts the one wake, and the hook loads each card once.
// - `rewatch`: a rescan on the folder of 100 cards: the request to watch it again sent through the
//   channel, through the `testing` feature's `report_rescan`, then a settle whose after-drain hook
//   watches the folder again, which walks it and watches each folder under it. Only on Linux and
//   Android, the only targets where a rescan sends it; elsewhere it times the rescan that sends
//   nothing, and a settle.
// - `register_held`: what `artic::run` adds to the runner of an app whose build started hot reload,
//   through the `testing` feature's `register`: the hook registered and the runner's hold taken,
//   then the runner dropped, which ends the service. Each run starts a service of its own first,
//   untimed, so the inputs are made one at a time.
// - `register_unheld`: the same for the runner of an app whose build started none, while an earlier
//   app's runner holds a running service, which the drop leaves alone.
// - `changed_views`: the watcher thread sorting one write event's three paths, a view, an editor's
//   backup and a Rust file, into the views that changed.
// - `changed_views_rescan`: the watcher thread's answer to a rescan, which the watcher asks for
//   once it has lost events: the watched folder counted, then, as once it's due, every view under
//   it, a folder of 100 cards and a file that isn't a view, listed through `Debounce::due_views`
//   with nothing else waiting.
// - `changed_views_folder`: the same for a folder renamed in, which the watcher names alone: the
//   folder counted, then every view under it listed once it's due.
// - `debounce`: the watcher thread's bookkeeping for a burst of 100 changed files, each recorded,
//   then all taken once due, through the `testing` feature's `xaml::testing::Debounce`.
//
// Starting the service, on an empty folder and on one of 100 views, and a code type's `create`
// under hot reload, `create_watched` and `create_unwatched`, are in the fixture app's `hot_reload`
// bench, which has code types.
//
// The views are the compiler's card fixture, a border holding a text block. The loader is built
// once, by `testing::start`, as an app's is by `HotReload::start`, which watches nothing in the
// `bench` profile, where debug assertions are off. Compare against main as the core benches do:
//
//   cargo bench -p artic --bench xaml_hot_reload -- --save-baseline main
//   cargo bench -p artic --bench xaml_hot_reload -- --baseline main
//
// Each bench checks once, before it's timed, the idle settle that it hands `on_reload` nothing and
// each reload that it hands it the card once, or every card once after a rescan, the rescan on
// Linux and Android that a view written in a subfolder the watcher didn't watch then reloads
// (`testing::make_unseen_subfolder`, which needs a non-root user) and elsewhere that it hands
// `on_reload` nothing, the held runner's drop that the card no longer reloads and the unheld one's
// that it still does, the debounce that no file is due before its interval and every one is after
// it, the event that one view changed, and the rescan and the folder renamed in that every view
// did.

use artic::core::tree::UiTree;
use artic::element::Application;
use artic::render::TargetKind;
use artic::xaml::namespaces;
use artic::xaml::testing::{self, Debounce, changed_views, reload_due, report_due, reported_path};
use artic_platform::{AppHandler, Host, Runner, Waker};
use artic_test::doubles::{Blank, Idle};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use notify::event::{DataChange, Event, EventKind, Flag, ModifyKind, RenameMode};
use std::cell::Cell;
use std::convert::Infallible;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const BORDER: &str = include_str!("../../artic-xaml-lang/tests/fixtures/border.xaml");

/// What a bench checks once before it's timed, given its step, a settle, and the count of views
/// `on_reload` heard of.
type Check = Box<dyn FnOnce(&mut dyn FnMut(), &mut dyn FnMut(), &Cell<u32>)>;

/// The check that one round, the step and a settle, makes `on_reload` hear of `reloads` views.
fn reloading(name: &'static str, reloads: u32) -> Check {
    Box::new(move |step, settle, heard| {
        step();
        settle();
        assert_eq!(heard.get(), reloads, "{name}: the views on_reload heard of");
    })
}

/// A host with no windows whose loop times, as `name`, `step` and then the app's `woken`, after
/// `check`.
struct Timing<'a> {
    criterion: &'a mut Criterion,
    name: &'static str,
    step: Box<dyn FnMut()>,
    heard: Rc<Cell<u32>>,
    check: Check,
}

impl Host for Timing<'_> {
    type Error = Infallible;

    fn targets(&self) -> TargetKind {
        TargetKind::Pixels
    }

    fn run(self, mut app: impl AppHandler + 'static) -> Result<(), Infallible> {
        let Timing {
            criterion,
            name,
            mut step,
            heard,
            check,
        } = self;
        app.started(&mut Idle, Waker::new(|| {}));
        check(&mut step, &mut || app.woken(&mut Idle), &heard);
        let mut group = criterion.benchmark_group("xaml_hot_reload");
        group.bench_function(name, |b| {
            b.iter(|| {
                step();
                app.woken(&mut Idle);
            });
        });
        group.finish();
        Ok(())
    }
}

/// Runs an app that runs hot reload on `views` and times `step` and a settle as `name`, checking
/// first that one round reloads `reloads` views.
fn time_settles(
    c: &mut Criterion,
    views: &Path,
    name: &'static str,
    step: Box<dyn FnMut()>,
    reloads: u32,
) {
    time_checked(
        c,
        views,
        name,
        step,
        reloading(name, reloads),
        start_counting,
    );
}

/// Runs an app that runs hot reload on `views` and times `step` and a settle as `name`, after
/// `check`.
fn time_checked(
    c: &mut Criterion,
    views: &Path,
    name: &'static str,
    step: Box<dyn FnMut()>,
    check: Check,
    start: fn(&Path, Rc<Cell<u32>>),
) {
    let heard = Rc::new(Cell::new(0_u32));
    let counted = Rc::clone(&heard);
    let views = views.to_path_buf();
    let app = artic::App::new(move |tree| {
        start(&views, counted);
        Application::new().build(tree)
    });
    let host = Timing {
        criterion: c,
        name,
        step,
        heard,
        check,
    };
    artic::run(host, Blank, app).expect("the run ends");
}

/// Starts hot reload on `views` as an app does, with an `on_reload` that counts in `heard` the
/// views it hears of that loaded.
fn start_counting(views: &Path, heard: Rc<Cell<u32>>) {
    testing::start(namespaces(), Some(views), move |_, reload| {
        heard.set(heard.get() + u32::from(reload.result.is_ok()));
    });
}

/// A temporary views folder holding the card, and the card's path as the watcher reports it.
fn card_folder(source: &str) -> (TempDir, PathBuf) {
    let root = tempfile::tempdir().expect("a temporary folder");
    std::fs::write(root.path().join("card.xaml"), source).expect("a view file");
    let card = reported_path(root.path(), "card.xaml");
    (root, card)
}

/// The settle of an app that runs hot reload with no file due.
fn idle_settle(c: &mut Criterion) {
    let root = tempfile::tempdir().expect("a temporary folder");
    time_settles(c, root.path(), "idle_settle", Box::new(|| {}), 0);
}

/// Sends the card through the service's channel and reloads it in the settle's hook.
fn reload_card(
    c: &mut Criterion,
    name: &'static str,
    source: &str,
    start: fn(&Path, Rc<Cell<u32>>),
) {
    let (root, card) = card_folder(source);
    time_checked(
        c,
        root.path(),
        name,
        Box::new(move || report_due(card.clone())),
        reloading(name, 1),
        start,
    );
}

/// Reloads a plain card and one whose declared code type the registry doesn't hold.
fn reload(c: &mut Criterion) {
    reload_card(c, "reload", BORDER, start_counting);
    let source = BORDER.replace("<Border ", r#"<Border x:Class="app::Missing" "#);
    reload_card(c, "reload_unknown_code_type", &source, |views, heard| {
        testing::start(namespaces(), Some(views), move |_, reload| {
            if heard.get() == 0 {
                let errors = reload.result.expect_err("the code type is unregistered");
                let messages: Vec<_> = errors.iter().map(|error| error.message.as_str()).collect();
                assert_eq!(
                    messages,
                    [
                        "`Border` can't be the root of a view with a code type",
                        "`app::Missing` isn't a registered type"
                    ]
                );
            }
            heard.set(heard.get() + 1);
        });
    });
}

/// Saves and settles the card with a failure record and a real surface to display it on.
fn overlay(c: &mut Criterion) {
    let (folder, card) = card_folder(BORDER);
    testing::start(namespaces(), Some(folder.path()), |_, _| {});
    let mut tree = UiTree::new();
    let window = artic::element::Surface::new().build(&mut tree);
    let app = Application::new().surfaces([window]).build(&mut tree);
    let mut runner = Runner::new(
        tree,
        Blank,
        Box::new(artic_text::Engine::without_fonts()),
        app.id(),
    );
    testing::register(&mut runner);
    runner.started(&mut Idle, Waker::new(|| {}));
    let invalid = |count| {
        let attributes: String = (0..count)
            .map(|index| format!(" Unknown{index}=\"1\""))
            .collect();
        format!("<Border xmlns=\"https://artic.rs/ui\"{attributes}/>")
    };
    let bad = invalid(12);
    let capped = invalid(150);
    let save = |runner: &mut Runner<Blank>, file: &Path, content: &str| {
        std::fs::write(file, content).expect("the card was saved");
        report_due(file.to_owned());
        runner.woken(&mut Idle);
    };
    let mut group = c.benchmark_group("xaml_hot_reload");
    for (name, source, count) in [
        ("reload_failed", &bad, 12),
        ("reload_failed_capped", &capped, 21),
    ] {
        save(&mut runner, &card, source);
        let lines = testing::failing();
        assert_eq!(lines.len(), count);
        if count == 12 {
            assert!(lines.iter().all(|line| !line.ends_with("not shown")));
        } else {
            assert!(lines[20].ends_with("130 more problems not shown"));
        }
        save(&mut runner, &card, BORDER);
        assert!(testing::failing().is_empty());

        group.bench_function(name, |b| {
            b.iter_custom(|iterations| {
                let mut duration = Duration::ZERO;
                for _ in 0..iterations {
                    save(&mut runner, &card, BORDER);
                    let start = Instant::now();
                    save(&mut runner, &card, source);
                    duration += start.elapsed();
                }
                duration
            });
        });
    }
    group.bench_function("reload_fixed", |b| {
        b.iter(|| {
            save(&mut runner, &card, &bad);
            save(&mut runner, &card, BORDER);
        });
    });
    save(&mut runner, &card, &bad);
    group.bench_function("idle_settle_overlay", |b| {
        b.iter(|| runner.woken(&mut Idle));
    });

    let mut cards = vec![card];
    for index in 1..7 {
        let file = reported_path(folder.path(), &format!("card{index}.xaml"));
        save(&mut runner, &file, &bad);
        cards.push(file);
    }
    assert_eq!(
        testing::failing().last().map(String::as_str),
        Some("and 2 more files with problems")
    );
    let mut next = cards.iter().cycle();
    group.bench_function("reload_failed_many_files", |b| {
        b.iter(|| save(&mut runner, next.next().unwrap(), &bad));
    });
    group.finish();
}

/// A reload of the card sent twice before the settle, which loads it once.
fn reload_reported_twice(c: &mut Criterion) {
    let (root, card) = card_folder(BORDER);
    let step = move || {
        report_due(card.clone());
        report_due(card.clone());
    };
    time_settles(c, root.path(), "reload_reported_twice", Box::new(step), 1);
}

/// A temporary views folder holding [`FILES`] cards and a file that isn't a view, the folder's
/// resolved path, as the service watches it, and the rescan event the watcher sends.
fn cards_folder() -> (TempDir, PathBuf, Event) {
    let root = tempfile::tempdir().expect("a temporary folder");
    for index in 0..FILES {
        std::fs::write(root.path().join(format!("card{index}.xaml")), BORDER).expect("a view file");
    }
    std::fs::write(root.path().join("notes.txt"), "").expect("a file");
    let watched = testing::watched_folder(root.path());
    (
        root,
        watched,
        Event::new(EventKind::Other).set_flag(Flag::Rescan),
    )
}

/// Every view of a folder of cards, as a rescan lists them, sent and loaded by one settle.
fn reload_rescanned(c: &mut Criterion) {
    let (root, watched, rescan) = cards_folder();
    let cards = Debounce::default().due_views(changed_views(&watched, rescan));
    let step = move || {
        for card in &cards {
            report_due(card.clone());
        }
    };
    let reloads = u32::try_from(FILES).expect("a count of views");
    time_settles(c, root.path(), "reload_rescanned", Box::new(step), reloads);
}

/// A rescan's request sent through the service's channel, and the folder of cards watched again by
/// the settle's hook, as on Linux and Android; elsewhere a rescan sends nothing, and the bench
/// times that.
fn rewatch(c: &mut Criterion) {
    let (root, watched, _) = cards_folder();
    let check = watched_again(watched.join("sub"));
    time_checked(
        c,
        root.path(),
        "rewatch",
        Box::new(testing::report_rescan),
        check,
        start_counting,
    );
}

/// The check that a rescan watches the folder again: a subfolder `sub` the watcher doesn't watch is
/// made, the rescan sent and settled, then a view written in it reaches `on_reload` within two
/// seconds.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn watched_again(sub: PathBuf) -> Check {
    Box::new(move |step, settle, heard| {
        testing::make_unseen_subfolder(&sub);
        step();
        settle();
        std::fs::write(sub.join("card.xaml"), BORDER).expect("a view file");
        let deadline = Instant::now() + Duration::from_secs(2);
        while heard.get() == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            settle();
        }
        assert!(
            heard.get() > 0,
            "rewatch: a view in a subfolder made unseen didn't reload"
        );
    })
}

/// The check off Linux and Android, where a rescan sends nothing: the rescan reloads nothing.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn watched_again(_sub: PathBuf) -> Check {
    reloading("rewatch", 0)
}

/// The runner of an app with no windows, as [`artic::run`] makes it but with no fonts, and with no
/// hook registered.
fn runner() -> Runner<Blank> {
    let mut tree = UiTree::new();
    let root = Application::new().build(&mut tree);
    Runner::new(
        tree,
        Blank,
        Box::new(artic_text::Engine::without_fonts()),
        root.id(),
    )
}

/// Whether the thread's service runs: the card, sent and drained, reaches `on_reload`, which counts
/// it in `heard`.
fn reloads(card: &Path, heard: &Cell<u32>) -> bool {
    let before = heard.get();
    report_due(card.to_path_buf());
    reload_due(&mut UiTree::new());
    heard.get() > before
}

/// Registering the hook on the runner of an app whose build started hot reload, then dropping it,
/// which ends the service.
fn register_held(c: &mut Criterion) {
    let (root, card) = card_folder(BORDER);
    let heard = Rc::new(Cell::new(0_u32));
    start_counting(root.path(), Rc::clone(&heard));
    let mut held = runner();
    testing::register(&mut held);
    assert!(reloads(&card, &heard), "the started service runs");
    drop(held);
    assert!(
        !reloads(&card, &heard),
        "the holding runner's drop ends the service"
    );

    let mut group = c.benchmark_group("xaml_hot_reload");
    group.bench_function("register_held", |b| {
        b.iter_batched(
            || {
                start_counting(root.path(), Rc::clone(&heard));
                runner()
            },
            |mut runner| {
                testing::register(&mut runner);
                drop(runner);
            },
            BatchSize::PerIteration,
        );
    });
    group.finish();
}

/// Registering the hook on the runner of an app whose build started no hot reload, then dropping
/// it, while an earlier app's runner holds a running service, which the drop leaves alone.
fn register_unheld(c: &mut Criterion) {
    let (root, card) = card_folder(BORDER);
    let heard = Rc::new(Cell::new(0_u32));
    start_counting(root.path(), Rc::clone(&heard));
    let mut holder = runner();
    testing::register(&mut holder);
    let mut unheld = runner();
    testing::register(&mut unheld);
    drop(unheld);
    assert!(reloads(&card, &heard), "the service runs past the drop");

    let mut group = c.benchmark_group("xaml_hot_reload");
    group.bench_function("register_unheld", |b| {
        b.iter_batched(
            runner,
            |mut runner| {
                testing::register(&mut runner);
                drop(runner);
            },
            BatchSize::SmallInput,
        );
    });
    group.finish();
    drop(holder);
    assert!(
        !reloads(&card, &heard),
        "the holder's drop ends the service"
    );
}

/// One write event's paths sorted into the views that changed.
fn changed(c: &mut Criterion) {
    let event = ["views/card.xaml", "views/card.xaml~", "src/main.rs"]
        .iter()
        .fold(
            Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content))),
            |event, path| event.add_path(PathBuf::from(path)),
        );
    assert_eq!(
        changed_views(Path::new("views"), event.clone()).collect::<Vec<_>>(),
        [PathBuf::from("views/card.xaml")]
    );

    let mut group = c.benchmark_group("xaml_hot_reload");
    group.bench_function("changed_views", |b| {
        b.iter_batched(
            || event.clone(),
            |event| black_box(changed_views(Path::new("views"), event).count()),
            BatchSize::SmallInput,
        );
    });
    group.finish();
}

/// The views of a rescanned folder.
fn changed_rescan(c: &mut Criterion) {
    let (_root, watched, rescan) = cards_folder();
    assert_eq!(
        Debounce::default()
            .due_views(changed_views(&watched, rescan.clone()))
            .len(),
        FILES
    );

    let mut group = c.benchmark_group("xaml_hot_reload");
    group.bench_function("changed_views_rescan", |b| {
        b.iter_batched(
            || rescan.clone(),
            |rescan| {
                black_box(
                    Debounce::default()
                        .due_views(changed_views(&watched, rescan))
                        .len(),
                )
            },
            BatchSize::SmallInput,
        );
    });
    group.finish();
}

/// The views of a folder renamed in.
fn changed_folder(c: &mut Criterion) {
    let (_root, watched, _) = cards_folder();
    let renamed =
        Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::To))).add_path(watched.clone());
    assert_eq!(
        Debounce::default()
            .due_views(changed_views(&watched, renamed.clone()))
            .len(),
        FILES
    );

    let mut group = c.benchmark_group("xaml_hot_reload");
    group.bench_function("changed_views_folder", |b| {
        b.iter_batched(
            || renamed.clone(),
            |renamed| {
                black_box(
                    Debounce::default()
                        .due_views(changed_views(&watched, renamed))
                        .len(),
                )
            },
            BatchSize::SmallInput,
        );
    });
    group.finish();
}

/// The files of one burst, and the views of a rescanned folder.
const FILES: usize = 100;

/// Records each of `files` as changed at `now`, then takes the ones due a second later.
fn debounce_burst(files: Vec<PathBuf>, now: Instant) -> Vec<PathBuf> {
    let mut debounce = Debounce::default();
    for file in files {
        debounce.push(file, now);
    }
    debounce.take_due(now + Duration::from_secs(1))
}

/// A burst of changed files recorded and taken once due.
fn debounce(c: &mut Criterion) {
    let files: Vec<PathBuf> = (0..FILES)
        .map(|index| PathBuf::from(format!("views/view{index}.xaml")))
        .collect();
    let now = Instant::now();
    let mut early = Debounce::default();
    for file in &files {
        early.push(file.clone(), now);
    }
    assert_eq!(early.take_due(now), Vec::<PathBuf>::new());
    assert_eq!(debounce_burst(files.clone(), now).len(), FILES);

    let mut group = c.benchmark_group("xaml_hot_reload");
    group.bench_function("debounce", |b| {
        b.iter_batched(
            || files.clone(),
            |files| black_box(debounce_burst(files, black_box(now))),
            BatchSize::SmallInput,
        );
    });
    group.finish();
}

criterion_group!(
    benches,
    idle_settle,
    reload,
    overlay,
    reload_reported_twice,
    reload_rescanned,
    rewatch,
    register_held,
    register_unheld,
    debounce,
    changed,
    changed_rescan,
    changed_folder
);
criterion_main!(benches);
