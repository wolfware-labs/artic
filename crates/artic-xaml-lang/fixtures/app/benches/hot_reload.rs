// What view hot reload costs, with the service started on a temporary views folder:
//
// - `start`: starting the service on an empty folder: the loader's registry, the watcher and its
//   thread, and the end of the service it replaces.
// - `start_scan`: the same on a folder of 100 views, the login view among them, which the service
//   reads once to map each view's code type to its file, so the difference to `start` is the scan.
// - `create_watched`: `LoginView::create`, whose file, a copy of the login view, the service mapped
//   at start: the file read, loaded through the `Loader`, and its root taken as the code type. A
//   reload loads a saved file through the same steps, so this times it too, less the hook's handing
//   of it to `on_reload`.
// - `create_unwatched`: `FixtureApp::create`, which no file in the folder names: the service's
//   lookup finds nothing and the view builds through its compiled `build`, so what hot reload adds
//   to a compiled view. Both also time the service recording the view, which a reload swaps.
// - `create_failed`: a watched login fails again while a failed save stays in full.
// - `swap`: a reload of the login view's file with one live login view: the file sent through the
//   service's channel as its watcher thread sends it, then the after-drain hook, which loads the
//   file, checks the view, builds the file into it in place of its content
//   (`Checked::build_into`, which points its named handles at the new nodes through
//   `TypeInfo::rebind_view`) and frees the old content. The facade's `xaml_hot_reload` bench times
//   the reload of a view with no code type, which is built and freed.
// - `swap_two_views` reloads the same file into two live views in one call.
//
// The service is started by `testing::start`, as an app's is by `HotReload::start`, which watches
// nothing in the `bench` profile, where debug assertions are off. Compare against main as the
// core benches do:
//
//   cargo bench -p artic-xaml-compiler-fixture-app --bench hot_reload -- --save-baseline main
//   cargo bench -p artic-xaml-compiler-fixture-app --bench hot_reload -- --baseline main
//
// The bench checks once, before it's timed, that the login view is built from its file after the
// scanning start and compiled after the empty one, that the watched view is built from its file,
// which says something else than the compiled one does, and the unwatched one is built compiled,
// and that the swap swaps the live view, which then says what the saved file says, with as many
// nodes in the tree as before.

mod common;
#[path = "../tests/common/mod.rs"]
mod views;

use artic::core::tree::UiTree;
use artic::xaml::{namespaces, testing};
use artic_xaml_compiler_fixture_app::views::app::FixtureApp;
use artic_xaml_compiler_fixture_app::views::login::LoginView;
use common::bench_build;
use criterion::{Criterion, criterion_group, criterion_main};
use std::cell::RefCell;
use std::hint::black_box;
use std::path::Path;
use std::rc::Rc;
use views::{COMPILED, login_status, status};

const LOGIN: &str = include_str!("../src/views/login.xaml");
const CARD: &str = include_str!("../src/views/card.xaml");

/// What the login view's status line says in the file, and not in the compiled view.
const FROM_FILE: &str = "From file";

/// What the login view's status line says once its file is saved again.
const SWAPPED: &str = "Swapped";

/// The number of views in the scanned folder.
const VIEWS: usize = 100;

/// Starts the service on `views` as an app does, with an `on_reload` that is never called.
fn start(views: &Path) {
    testing::start(namespaces(), Some(views), |_, _| panic!("nothing is saved"));
}

/// Starting the service on an empty folder, and on one that holds `VIEWS` views, the login view and
/// cards that name no code type.
fn starting(c: &mut Criterion) {
    let empty = tempfile::tempdir().expect("a temporary folder");
    let full = tempfile::tempdir().expect("a temporary folder");
    std::fs::write(
        full.path().join("login.xaml"),
        LOGIN.replace(COMPILED, FROM_FILE),
    )
    .expect("a view file");
    for index in 1..VIEWS {
        std::fs::write(full.path().join(format!("view{index}.xaml")), CARD).expect("a view file");
    }
    assert_eq!(
        std::fs::read_dir(full.path()).expect("the folder").count(),
        VIEWS
    );
    start(full.path());
    assert_eq!(login_status(), FROM_FILE);
    start(empty.path());
    assert_eq!(login_status(), COMPILED);

    let mut group = c.benchmark_group("hot_reload");
    for (name, views) in [("start", empty.path()), ("start_scan", full.path())] {
        group.bench_function(name, |b| b.iter(|| start(black_box(views))));
    }
    group.finish();
}

/// `LoginView::create` for a view whose file the service maps, and `FixtureApp::create` for one it
/// doesn't, into fresh trees.
fn create(c: &mut Criterion) {
    let root = tempfile::tempdir().expect("a temporary folder");
    std::fs::write(
        root.path().join("login.xaml"),
        LOGIN.replace(COMPILED, FROM_FILE),
    )
    .expect("a view file");
    start(root.path());

    let mut tree = UiTree::new();
    let login = LoginView::create(&mut tree);
    assert_eq!(status(&tree, login), FROM_FILE);
    assert_eq!(tree.len(), 5);
    let mut tree = UiTree::new();
    let app = FixtureApp::create(&mut tree);
    assert_eq!(tree.len(), 3);
    assert!(tree.get_as::<FixtureApp>(app.id()).is_some());

    let mut group = c.benchmark_group("hot_reload");
    group.bench_function("create_watched", |b| bench_build(b, LoginView::create));
    group.bench_function("create_unwatched", |b| bench_build(b, FixtureApp::create));

    std::fs::write(
        root.path().join("login.xaml"),
        LOGIN.replace("Margin=", "Unknown="),
    )
    .expect("a broken login");
    let card = testing::reported_path(root.path(), "card.xaml");
    std::fs::write(
        &card,
        r#"<Border xmlns="https://artic.rs/ui" Bad="1" Worse="2"/>"#,
    )
    .expect("a broken card");
    testing::start(namespaces(), Some(root.path()), |_, _| {});
    testing::report_due(card);
    testing::reload_due(&mut UiTree::new());
    let saved = testing::failing();
    assert_eq!(saved.len(), 2);
    for _ in 0..2 {
        assert_eq!(login_status(), COMPILED);
        let lines = testing::failing();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[..2], saved);
    }
    group.bench_function("create_failed", |b| bench_build(b, LoginView::create));
    group.finish();
}

/// Reloads a saved file with one or two live login views.
fn swap(c: &mut Criterion) {
    swap_views(c, "swap", 1);
    swap_views(c, "swap_two_views", 2);
}

/// Sends the saved file through the service's channel and drains it as the watcher does.
fn swap_views(c: &mut Criterion, name: &str, count: usize) {
    let root = tempfile::tempdir().expect("a temporary folder");
    let file = root.path().join("login.xaml");
    std::fs::write(&file, LOGIN.replace(COMPILED, FROM_FILE)).expect("a view file");
    let swapped = Rc::new(RefCell::new(None));
    let heard = Rc::clone(&swapped);
    testing::start(namespaces(), Some(root.path()), move |_, reload| {
        heard.replace(Some(reload.result.expect("the file loads")));
    });
    let mut tree = UiTree::new();
    let logins: Vec<_> = (0..count).map(|_| LoginView::create(&mut tree)).collect();
    let nodes = tree.len();
    std::fs::write(&file, LOGIN.replace(COMPILED, SWAPPED)).expect("a view file");
    let due = testing::reported_path(root.path(), "login.xaml");

    testing::report_due(due.clone());
    testing::reload_due(&mut tree);
    let expected = logins.iter().map(|login| login.id()).collect();
    assert_eq!(*swapped.borrow(), Some(expected));
    for login in logins {
        assert_eq!(status(&tree, login), SWAPPED);
    }
    assert_eq!(tree.len(), nodes);

    let mut group = c.benchmark_group("hot_reload");
    group.bench_function(name, |b| {
        b.iter(|| {
            testing::report_due(black_box(due.clone()));
            testing::reload_due(&mut tree);
        });
    });
    group.finish();
}

criterion_group!(benches, starting, create, swap);
criterion_main!(benches);
