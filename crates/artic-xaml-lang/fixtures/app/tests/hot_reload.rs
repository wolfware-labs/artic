// A code type's generated `create` under the facade's hot reload: the service reads each `.xaml`
// file under the watched folder once, maps the code type its `x:Class` names to the file, and
// `create` builds that code type from the file. The files here are the fixture's own views, copied
// into temporary folders and edited, so the code types are `LoginView` and `FixtureApp`.
//
// The tests drive the service's UI-thread side directly, with `testing::report_due` and
// `testing::reload_due`, in place of a runner and a watcher; the watcher and the runner are the
// facade's own tests, but for the service ending with the runner of the app that started it, which
// runs apps on a host with no windows. Hot reload runs in debug builds only, so the file builds in
// them alone. The fixture's default `hot-reload` feature builds it, so `cargo test -p
// artic-xaml-compiler-fixture-app` runs it, and `--no-default-features` skips it.

#![cfg(debug_assertions)]

mod common;

use artic::UiType as _;
use artic::controls::TextBlock;
use artic::core::testing::wake_turn;
use artic::core::tree::{Handle, TreeKind, UiTree};
use artic::element::Application;
use artic::render::TargetKind;
use artic::xaml::testing::{
    Debounce, capture_logs, changed_views, logged, recorded, reload_due, report_due, reported_path,
    watched_folder,
};
use artic::xaml::{HotReload, Reload, namespaces};
use artic_platform::{AppHandler, Host, Waker};
use artic_test::doubles::{Blank, Idle};
use artic_xaml_compiler_fixture_app::views::app::FixtureApp;
use artic_xaml_compiler_fixture_app::views::login::LoginView;
use common::{COMPILED, login_status, status};
use log::Level;
use notify::event::{Event, EventKind, Flag};
use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tempfile::TempDir;

const LOGIN: &str = include_str!("../src/views/login.xaml");
const APP: &str = include_str!("../src/views/app.xaml");

/// The login view with a status line that says `status`, so a view built from it shows it.
fn login(status: &str) -> String {
    LOGIN.replace(COMPILED, status)
}

/// The app's view with a greeting that says `greeting`.
fn app(greeting: &str) -> String {
    APP.replace("Hello", greeting)
}

/// A view that writes no code type, which `on_reload` is handed when it loads.
fn plain() -> String {
    r#"<Border xmlns="https://artic.rs/ui" Padding="8"/>"#.to_owned()
}

/// The login view with a margin that isn't one, which fails to load.
fn with_bad_margin() -> String {
    LOGIN.replace(r#"Margin="16""#, r#"Margin="wide""#)
}

/// A temporary folder holding `views/`, with each of `files` written under it, `(name, text)`.
fn folder(files: &[(&str, String)]) -> (TempDir, PathBuf) {
    let root = tempfile::tempdir().expect("a temporary folder");
    let views = root.path().join("views");
    std::fs::create_dir(&views).expect("the views folder");
    for (name, text) in files {
        std::fs::write(views.join(name), text).expect("a view file");
    }
    (root, views)
}

/// What an app built in `tree` greets with: the text of the first block under its surface.
fn greeting(tree: &UiTree, app: Handle<FixtureApp>) -> String {
    let surface = tree
        .children(TreeKind::Logical, app.id())
        .next()
        .expect("the surface");
    let block = tree
        .children(TreeKind::Logical, surface)
        .next()
        .expect("the greeting");
    tree.get_as::<TextBlock>(block)
        .expect("a text block")
        .text
        .get()
}

/// The reloads `on_reload` heard of, each as the test notes it.
type Noted<T> = Rc<RefCell<Vec<T>>>;

/// The reloads `on_reload` heard of, by the file's name, and whether each loaded.
type Heard = Noted<(String, bool)>;

/// Starts hot reload on `views`, with an `on_reload` that notes each reload with `note` in the
/// returned list and frees the view it loaded.
fn start_noting<T: 'static>(views: &Path, note: fn(&Reload) -> T) -> Noted<T> {
    let heard = Noted::default();
    let noted = Rc::clone(&heard);
    HotReload::start(namespaces(), Some(views), move |tree, reload| {
        noted.borrow_mut().push(note(&reload));
        if let Ok(view) = reload.result {
            tree.free(view.root);
        }
    });
    heard
}

/// Starts hot reload on `views`, noting each reload by the file's name, and whether it loaded.
fn start(views: &Path) -> Heard {
    start_noting(views, note)
}

/// The name of the reloaded file, and whether it loaded.
fn note(reload: &Reload) -> (String, bool) {
    let name = reload
        .file
        .file_name()
        .expect("a file name")
        .to_string_lossy()
        .into_owned();
    (name, reload.result.is_ok())
}

/// The name of the reloaded file, and the messages of its problems, none when it loaded.
fn problems(reload: &Reload) -> (String, Vec<String>) {
    let (name, _) = note(reload);
    let messages = reload
        .result
        .as_ref()
        .err()
        .into_iter()
        .flat_map(|diagnostics| {
            diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message.clone())
        })
        .collect();
    (name, messages)
}

/// The warnings the current thread logged since [`capture_logs`].
fn warnings() -> Vec<(Level, String)> {
    logged()
        .into_iter()
        .filter(|(level, _)| *level == Level::Warn)
        .collect()
}

/// Reports the view `name` under `views` due, as the watcher thread does, and runs the runner's
/// after-drain hook on `tree`.
fn reload(tree: &mut UiTree, views: &Path, name: &str) {
    report_due(reported_path(views, name));
    reload_due(tree);
}

// A code type builds from the file that names it, whatever the file is called: the service maps the
// type to the file it reads at start.
#[test]
fn a_code_type_builds_from_the_file_that_names_it() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start(&views);
    let mut tree = UiTree::new();

    let built = LoginView::create(&mut tree);

    assert_eq!(status(&tree, built), "From file");
    assert_eq!(tree.len(), 5);
    assert_eq!(*heard.borrow(), []);
}

// The service records each view `create` builds, from its file or compiled, and drops the views the
// tree no longer holds each time it records one, so a code type created and freed over and over
// keeps one record, and one created and kept keeps one per view.
#[test]
fn the_service_records_only_the_views_the_tree_still_holds() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    start(&views);
    let mut tree = UiTree::new();

    for _ in 0..100 {
        let login = LoginView::create(&mut tree);
        tree.free(login.id());
    }
    let once = recorded::<LoginView>();
    let kept = [(); 3].map(|_| LoginView::create(&mut tree));
    let app = FixtureApp::create(&mut tree);

    assert_eq!(once, 1);
    assert_eq!(recorded::<LoginView>(), kept.len());
    assert_eq!(recorded::<FixtureApp>(), 1);
    assert!(tree.contains(app.id()));
}

// A code type no file under the watched folder names builds through its compiled `build`, as does
// one whose file names it with no folder to watch at all.
#[test]
fn a_code_type_with_no_file_builds_compiled() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start(&views);
    let mut tree = UiTree::new();

    let app = FixtureApp::create(&mut tree);

    assert_eq!(greeting(&tree, app), "Hello");
    assert_eq!(*heard.borrow(), []);

    HotReload::start(namespaces(), None::<&Path>, |_, _| panic!("nothing loads"));
    let login = LoginView::create(&mut tree);

    assert_eq!(status(&tree, login), COMPILED);
}

// A file that can't be read as a view, or that writes no code type, isn't mapped: the code types
// it can't name build compiled, and nothing is reported.
#[test]
fn a_file_that_names_no_code_type_is_not_mapped() {
    let (_root, views) = folder(&[
        ("broken.xaml", "<UserControl".to_owned()),
        ("plain.xaml", plain()),
    ]);
    let heard = start(&views);
    let mut tree = UiTree::new();

    let login = LoginView::create(&mut tree);

    assert_eq!(status(&tree, login), COMPILED);
    assert_eq!(*heard.borrow(), []);
}

// A file that can't be read as a view keeps its mapping: a save that breaks it is reported when its
// code type is created, which builds compiled, and the next good save loads it again.
#[test]
fn a_file_saved_unparsable_stays_mapped_and_is_reported() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start(&views);
    std::fs::write(views.join("signin.xaml"), "<UserControl").expect("a view file");
    let mut tree = UiTree::new();

    reload(&mut tree, &views, "signin.xaml");
    let broken = LoginView::create(&mut tree);

    assert_eq!(status(&tree, broken), COMPILED);
    assert_eq!(
        *heard.borrow(),
        [
            ("signin.xaml".to_owned(), false),
            ("signin.xaml".to_owned(), false)
        ]
    );
    std::fs::write(views.join("signin.xaml"), login("Fixed")).expect("a view file");
    reload(&mut tree, &views, "signin.xaml");
    let fixed = LoginView::create(&mut tree);
    assert_eq!(status(&tree, fixed), "Fixed");
}

/// Starts hot reload on a folder whose one view `signin.xaml` is the login view, writes `content`
/// over it, and checks that `create` reports the failed load to `on_reload` and builds compiled,
/// leaving none of the load's nodes.
fn assert_failed_view_reported(content: impl AsRef<[u8]>) {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start(&views);
    std::fs::write(views.join("signin.xaml"), content).expect("a view file");
    let mut tree = UiTree::new();

    let built = LoginView::create(&mut tree);

    assert_eq!(status(&tree, built), COMPILED);
    assert_eq!(tree.len(), 5);
    assert_eq!(*heard.borrow(), [("signin.xaml".to_owned(), false)]);
}

// A mapped file that has a problem when the code type is created, here a margin that isn't one, is
// reported to `on_reload` and the view builds compiled, leaving none of the load's nodes.
#[test]
fn a_view_that_fails_at_creation_builds_compiled() {
    assert_failed_view_reported(with_bad_margin());
}

// A mapped file that now writes another code type is reported, since it no longer builds the one
// asked for, with the code type it no longer names, and the code type builds compiled; the map has
// moved, so the other code type builds from the file.
#[test]
fn a_view_that_now_names_another_code_type_builds_compiled() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start_noting(&views, problems);
    std::fs::write(views.join("signin.xaml"), app("From file")).expect("a view file");
    let mut tree = UiTree::new();

    let login = LoginView::create(&mut tree);

    assert_eq!(status(&tree, login), COMPILED);
    assert_eq!(tree.len(), 5);
    let mismatch = format!(
        "the view no longer names `{}` as its code type",
        LoginView::TYPE_INFO.rust_path
    );
    assert_eq!(
        *heard.borrow(),
        [("signin.xaml".to_owned(), vec![mismatch])]
    );
    let app = FixtureApp::create(&mut tree);
    assert_eq!(greeting(&tree, app), "From file");
}

// A mapped file saved with an `x:Class` that names a type the registry doesn't hold keeps its
// mapping, like one saved unreadable: each `create` of the code type loads it, reports the problem
// and builds compiled, until a good save builds from the file again.
#[test]
fn a_file_saved_with_an_unknown_code_type_stays_mapped_and_is_reported() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start(&views);
    let unknown = login("From file").replace("login::LoginView", "login::NoSuchView");
    std::fs::write(views.join("signin.xaml"), unknown).expect("a view file");
    let mut tree = UiTree::new();

    reload(&mut tree, &views, "signin.xaml");
    let first = LoginView::create(&mut tree);
    let second = LoginView::create(&mut tree);

    assert_eq!(status(&tree, first), COMPILED);
    assert_eq!(status(&tree, second), COMPILED);
    let reported = ("signin.xaml".to_owned(), false);
    assert_eq!(
        *heard.borrow(),
        [reported.clone(), reported.clone(), reported]
    );
    std::fs::write(views.join("signin.xaml"), login("Fixed")).expect("a view file");
    reload(&mut tree, &views, "signin.xaml");
    let fixed = LoginView::create(&mut tree);
    assert_eq!(status(&tree, fixed), "Fixed");
}

// A mapped file that can't be read when its code type is created, here because it isn't UTF-8, is
// reported to `on_reload` and the view builds compiled, leaving none of the load's nodes.
#[test]
fn an_unreadable_view_builds_compiled() {
    assert_failed_view_reported([0xff, 0xfe]);
}

/// Starts hot reload on `views`, removes `file`, its one view or the file that view links to, and
/// checks that `create` builds compiled, with nothing reported: a view that can't be read is no
/// longer mapped.
fn assert_removed_view_unmapped(views: &Path, file: &Path) {
    let heard = start(views);
    std::fs::remove_file(file).expect("the view file");
    let mut tree = UiTree::new();

    let login = LoginView::create(&mut tree);

    assert_eq!(status(&tree, login), COMPILED);
    assert_eq!(tree.len(), 5);
    assert_eq!(*heard.borrow(), []);
}

/// Reports every view under `views` due, as the watcher thread does once the watcher asks for a
/// rescan, and runs the runner's after-drain hook on `tree`.
fn rescan(tree: &mut UiTree, views: &Path) {
    let rescan = Event::new(EventKind::Other).set_flag(Flag::Rescan);
    for file in Debounce::default().due_views(changed_views(&watched_folder(views), rescan)) {
        report_due(file);
    }
    reload_due(tree);
}

// A save the watcher lost, here one that drops the view's code type, reloads on a rescan, which
// unmaps the code type: it builds compiled, and `on_reload` hears only the reload.
#[test]
fn a_rescan_unmaps_a_view_that_no_longer_names_its_code_type() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start(&views);
    std::fs::write(views.join("signin.xaml"), plain()).expect("a view file");
    let mut tree = UiTree::new();

    rescan(&mut tree, &views);
    let login = LoginView::create(&mut tree);

    assert_eq!(status(&tree, login), COMPILED);
    assert_eq!(*heard.borrow(), [("signin.xaml".to_owned(), true)]);
}

// A removed view file removes the view: its code type builds compiled, and `on_reload` hears
// nothing.
#[test]
fn a_removed_view_builds_compiled_unreported() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);

    assert_removed_view_unmapped(&views, &views.join("signin.xaml"));
}

// The same when the folder is reached through a link, as macOS's `/var` and Windows' paths without
// a `\\?\` prefix reach it: the files are found under the canonical folder the service keeps.
#[cfg(unix)]
#[test]
fn a_removed_view_under_a_linked_folder_builds_compiled_unreported() {
    let (root, _views) = folder(&[("signin.xaml", login("From file"))]);
    let link = root.path().join("link");
    std::os::unix::fs::symlink(root.path(), &link).expect("a link to the folder");

    let views = link.join("views");

    assert_removed_view_unmapped(&views, &views.join("signin.xaml"));
}

// The same when the view is a link in the folder to a file outside it: removing the link removes
// the view, though the file it named is still there.
#[cfg(unix)]
#[test]
fn a_removed_link_to_a_view_builds_compiled_unreported() {
    let (_root, views) = folder_linking_outside();

    assert_removed_view_unmapped(&views, &views.join("signin.xaml"));
}

// The same when the file outside the folder goes and the link stays, naming nothing: the view goes
// with the file.
#[cfg(unix)]
#[test]
fn a_link_left_dangling_builds_compiled_unreported() {
    let (root, views) = folder_linking_outside();

    assert_removed_view_unmapped(&views, &root.path().join("outside.xaml"));
}

/// Removes the view `signin.xaml` under `views`, creates the login view in `tree` while it's gone,
/// and writes the view again with a status line that says `again`. Returns the view created while
/// the file was gone.
fn remove_and_write_again(tree: &mut UiTree, views: &Path, again: &str) -> Handle<LoginView> {
    std::fs::remove_file(views.join("signin.xaml")).expect("the view file");
    let removed = LoginView::create(tree);
    std::fs::write(views.join("signin.xaml"), login(again)).expect("a view file");
    removed
}

// A removed view file written again at its path, as the watcher reports it, builds its code type
// from the file again, and only that reload is reported.
#[test]
fn a_removed_view_written_again_builds_from_it() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start(&views);
    let mut tree = UiTree::new();
    let removed = remove_and_write_again(&mut tree, &views, "Again");

    reload(&mut tree, &views, "signin.xaml");
    let again = LoginView::create(&mut tree);

    assert_eq!(status(&tree, removed), COMPILED);
    assert_eq!(status(&tree, again), "Again");
    assert_eq!(*heard.borrow(), [("signin.xaml".to_owned(), true)]);
}

// The same before the watcher reports the file back: the code type builds from the file at its
// path, and nothing is reported.
#[test]
fn a_removed_view_written_again_builds_from_it_before_its_reload() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start(&views);
    let mut tree = UiTree::new();
    let removed = remove_and_write_again(&mut tree, &views, "Again");

    let again = LoginView::create(&mut tree);

    assert_eq!(status(&tree, removed), COMPILED);
    assert_eq!(status(&tree, again), "Again");
    assert_eq!(*heard.borrow(), []);
}

/// A temporary folder holding `views/`, with the login view written as `outside.xaml` beside it and
/// a link `signin.xaml` in it to that file.
#[cfg(unix)]
fn folder_linking_outside() -> (TempDir, PathBuf) {
    let (root, views) = folder(&[]);
    let outside = root.path().join("outside.xaml");
    std::fs::write(&outside, login("From file")).expect("a view file");
    std::os::unix::fs::symlink(&outside, views.join("signin.xaml"))
        .expect("a link to the view file");
    (root, views)
}

// A save the watcher reports under the resolved path of a folder started through a link, as macOS
// reports `/private/var` for `/var`, loads: the service watches the folder by its resolved path.
#[cfg(unix)]
#[test]
fn a_save_under_a_linked_folder_reloads() {
    let (root, _views) = folder(&[("signin.xaml", login("From file"))]);
    let link = root.path().join("link");
    std::os::unix::fs::symlink(root.path(), &link).expect("a link to the folder");
    let heard = start(&link.join("views"));
    let mut tree = UiTree::new();

    reload(&mut tree, &link.join("views"), "signin.xaml");

    assert_eq!(*heard.borrow(), [("signin.xaml".to_owned(), true)]);
}

/// A temporary folder holding `views/`, with the login view written as `file` and a link `link` to
/// it beside it.
#[cfg(unix)]
fn folder_with_a_link(file: &str, link: &str) -> (TempDir, PathBuf) {
    let (root, views) = folder(&[(file, login("From file"))]);
    std::os::unix::fs::symlink(views.join(file), views.join(link))
        .expect("a link to the view file");
    (root, views)
}

// A view file and a link in the folder to it are one file: the code type builds from it, with no
// warning that two files name it.
#[cfg(unix)]
#[test]
fn a_view_and_a_link_to_it_are_one_file() {
    capture_logs();
    let (_root, views) = folder_with_a_link("a.xaml", "b.xaml");
    start(&views);
    let mut tree = UiTree::new();

    let built = LoginView::create(&mut tree);

    assert_eq!(status(&tree, built), "From file");
    assert_eq!(warnings(), []);
}

/// Starts hot reload on a folder holding the login view as `file` and a link `link` to it, removes
/// the link, and checks that the code type still builds from the file, with nothing reported.
#[cfg(unix)]
fn assert_view_kept_when_its_link_goes(file: &str, link: &str) {
    let (_root, views) = folder_with_a_link(file, link);
    let heard = start(&views);
    std::fs::remove_file(views.join(link)).expect("the link");
    let mut tree = UiTree::new();

    let built = LoginView::create(&mut tree);

    assert_eq!(status(&tree, built), "From file");
    assert_eq!(*heard.borrow(), []);
}

// A view file found under two paths, its own and a link's, keeps both: removing the link, which the
// scan finds last, leaves the code type building from the file.
#[cfg(unix)]
#[test]
fn removing_a_link_to_a_view_keeps_the_view() {
    assert_view_kept_when_its_link_goes("a.xaml", "b.xaml");
}

// The same when the scan finds the link first.
#[cfg(unix)]
#[test]
fn removing_a_link_found_first_keeps_the_view() {
    assert_view_kept_when_its_link_goes("b.xaml", "a.xaml");
}

// A link in the folder to a file outside it, replaced by a file of its own at the same path, is
// still one view: the code type builds from the new file, with no warning that two files name it.
#[cfg(unix)]
#[test]
fn a_link_replaced_by_a_file_is_one_view() {
    capture_logs();
    let (root, views) = folder(&[]);
    let outside = root.path().join("signin.xaml");
    std::fs::write(&outside, login("Outside")).expect("a view file");
    std::os::unix::fs::symlink(&outside, views.join("signin.xaml"))
        .expect("a link to the view file");
    let heard = start(&views);
    std::fs::remove_file(views.join("signin.xaml")).expect("the link");
    std::fs::write(views.join("signin.xaml"), login("Inside")).expect("a view file");
    let mut tree = UiTree::new();

    reload(&mut tree, &views, "signin.xaml");
    let built = LoginView::create(&mut tree);

    assert_eq!(status(&tree, built), "Inside");
    assert_eq!(*heard.borrow(), [("signin.xaml".to_owned(), true)]);
    assert_eq!(warnings(), []);
}

// The scan at start finds views in subfolders, and doesn't follow a link to a folder, so a link
// back to an ancestor can't loop.
#[cfg(unix)]
#[test]
fn the_scan_finds_subfolders_and_does_not_follow_links() {
    let (_root, views) = folder(&[]);
    let nested = views.join("login");
    std::fs::create_dir(&nested).expect("a subfolder");
    std::fs::write(nested.join("signin.xaml"), login("From file")).expect("a view file");
    std::os::unix::fs::symlink(&views, nested.join("back")).expect("a link to an ancestor");
    start(&views);
    let mut tree = UiTree::new();

    let built = LoginView::create(&mut tree);

    assert_eq!(status(&tree, built), "From file");
}

// The scan at start doesn't read a folder reached only through a link either: the view under it
// builds compiled, and nothing names it.
#[cfg(unix)]
#[test]
fn a_view_only_in_a_linked_folder_builds_compiled() {
    capture_logs();
    let (root, views) = folder(&[]);
    let real = root.path().join("real");
    std::fs::create_dir(&real).expect("a folder");
    std::fs::write(real.join("signin.xaml"), login("Linked")).expect("a view file");
    std::os::unix::fs::symlink(&real, views.join("linked")).expect("a link to the folder");
    let heard = start(&views);
    let mut tree = UiTree::new();

    let built = LoginView::create(&mut tree);

    assert_eq!(status(&tree, built), COMPILED);
    assert_eq!(*heard.borrow(), []);
    assert_eq!(warnings(), []);
}

// A file the watcher reports under two paths in one batch, its own and a link's, as when the link
// is made as the file is saved, loads once: `on_reload` hears of one reload, by the first path.
#[cfg(unix)]
#[test]
fn a_file_reported_under_two_paths_in_one_batch_reloads_once() {
    let (_root, views) = folder_with_a_link("a.xaml", "b.xaml");
    let heard = start(&views);
    let mut tree = UiTree::new();

    report_due(reported_path(&views, "a.xaml"));
    report_due(reported_path(&views, "b.xaml"));
    reload_due(&mut tree);

    assert_eq!(*heard.borrow(), [("a.xaml".to_owned(), true)]);
}

/// Makes the link `name` in `views` again, to `target`, which the watcher reports under the link's
/// path.
#[cfg(unix)]
fn link_again(views: &Path, name: &str, target: &Path) {
    std::fs::remove_file(views.join(name)).expect("the link");
    std::os::unix::fs::symlink(target, views.join(name)).expect("a link to the view file");
}

// A link in the folder to a view file outside it, made again to name another file, reloads: the
// file the link names now loads, and is reported under the link's path.
#[cfg(unix)]
#[test]
fn a_link_made_again_to_a_view_file_outside_the_folder_reloads() {
    let (root, views) = folder_linking_outside();
    let heard = start_noting(&views, |reload| {
        (reload.file.clone(), reload.result.is_ok())
    });
    let moved = root.path().join("moved.xaml");
    std::fs::write(&moved, login("Moved")).expect("a view file");
    link_again(&views, "signin.xaml", &moved);
    let mut tree = UiTree::new();

    reload(&mut tree, &views, "signin.xaml");
    let built = LoginView::create(&mut tree);

    assert_eq!(
        *heard.borrow(),
        [(reported_path(&views, "signin.xaml"), true)]
    );
    assert_eq!(status(&tree, built), "Moved");
}

// A view reloaded through a link to a file outside the folder, as when the link is made again,
// stays the link's path: once the link is removed, the code type builds compiled, with nothing
// reported, though the file it named is still there.
#[cfg(unix)]
#[test]
fn a_link_removed_after_a_reload_through_it_builds_compiled() {
    let (root, views) = folder_linking_outside();
    let heard = start(&views);
    link_again(&views, "signin.xaml", &root.path().join("outside.xaml"));
    let mut tree = UiTree::new();

    reload(&mut tree, &views, "signin.xaml");
    std::fs::remove_file(views.join("signin.xaml")).expect("the link");
    let built = LoginView::create(&mut tree);

    assert_eq!(status(&tree, built), COMPILED);
    assert_eq!(*heard.borrow(), [("signin.xaml".to_owned(), true)]);
}

// Two links to one file made in one batch are both its paths, though the file loads once: removing
// the first leaves the code type building from the file through the second.
#[cfg(unix)]
#[test]
fn two_links_made_in_one_batch_are_both_kept() {
    let (root, views) = folder(&[]);
    let outside = root.path().join("outside.xaml");
    std::fs::write(&outside, login("From file")).expect("a view file");
    let _heard = start(&views);
    std::os::unix::fs::symlink(&outside, views.join("v1.xaml")).expect("a link");
    std::os::unix::fs::symlink(&outside, views.join("v2.xaml")).expect("a link");
    let mut tree = UiTree::new();
    report_due(reported_path(&views, "v1.xaml"));
    report_due(reported_path(&views, "v2.xaml"));
    reload_due(&mut tree);
    std::fs::remove_file(views.join("v1.xaml")).expect("the link");

    let built = LoginView::create(&mut tree);

    assert_eq!(status(&tree, built), "From file");
}

// A save that makes a file name another code type moves it: the reload is delivered as loaded, with
// the code type the file builds now, the old code type builds compiled, and the new one builds from
// the file.
#[test]
fn a_reloaded_view_that_names_another_code_type_moves_the_map() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let loaded = Rc::new(Cell::new(false));
    let named = Rc::clone(&loaded);
    HotReload::start(namespaces(), Some(&views), move |tree, reload| {
        let view = reload.result.expect("the file loads");
        named.set(
            view.code_type
                .is_some_and(|info| std::ptr::eq(info, FixtureApp::TYPE_INFO)),
        );
        tree.free(view.root);
    });
    std::fs::write(views.join("signin.xaml"), app("From file")).expect("a view file");
    let mut tree = UiTree::new();

    reload(&mut tree, &views, "signin.xaml");

    assert!(loaded.get(), "the reload names the app's code type");
    let login = LoginView::create(&mut tree);
    assert_eq!(status(&tree, login), COMPILED);
    let app = FixtureApp::create(&mut tree);
    assert_eq!(greeting(&tree, app), "From file");
}

// A view renamed and then saved under its new name moves its code type to the new file, with no
// warning that two files name it.
#[test]
fn a_renamed_view_reloads_without_a_warning() {
    capture_logs();
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start(&views);
    std::fs::rename(views.join("signin.xaml"), views.join("renamed.xaml")).expect("a rename");
    std::fs::write(views.join("renamed.xaml"), login("Renamed")).expect("a view file");
    let mut tree = UiTree::new();

    reload(&mut tree, &views, "renamed.xaml");

    assert_eq!(*heard.borrow(), [("renamed.xaml".to_owned(), true)]);
    let built = LoginView::create(&mut tree);
    assert_eq!(status(&tree, built), "Renamed");
    assert_eq!(warnings(), []);
}

// Two files that name one code type are not guessed between: the service warns, naming both, and
// the code type builds compiled until one of them changes to another code type or goes.
#[test]
fn two_files_naming_one_code_type_build_it_compiled() {
    capture_logs();
    let (_root, views) = folder(&[("one.xaml", login("One")), ("two.xaml", login("Two"))]);
    let heard = start(&views);
    let mut tree = UiTree::new();

    let both = LoginView::create(&mut tree);

    assert_eq!(status(&tree, both), COMPILED);
    let [one, two] = ["one.xaml", "two.xaml"].map(|name| {
        std::fs::canonicalize(views.join(name))
            .expect("a view file")
            .display()
            .to_string()
    });
    let lines = logged();
    let named = format!(
        "`artic_xaml_compiler_fixture_app::views::login::LoginView` is the code type of several view files, {one}, {two}; \
     it builds compiled until one of them changes"
    );
    assert!(lines.contains(&(Level::Warn, named)), "{lines:?}");

    std::fs::write(views.join("one.xaml"), app("One")).expect("a view file");
    reload(&mut tree, &views, "one.xaml");
    let second = LoginView::create(&mut tree);
    assert_eq!(status(&tree, second), "Two");

    std::fs::write(views.join("one.xaml"), login("One")).expect("a view file");
    reload(&mut tree, &views, "one.xaml");
    let again = LoginView::create(&mut tree);
    assert_eq!(status(&tree, again), COMPILED);

    std::fs::remove_file(views.join("two.xaml")).expect("the view file");
    let last = LoginView::create(&mut tree);
    assert_eq!(status(&tree, last), "One");
    assert_eq!(
        *heard.borrow(),
        [("one.xaml".to_owned(), true), ("one.xaml".to_owned(), true)]
    );
}

// `on_reload` may create a watched view itself: it builds from its file, with no reentrant borrow.
// It creates the view once, so a load that failed and came back to it as a reload would end the
// test instead of looping.
#[test]
fn on_reload_may_create_a_watched_view() {
    let (_root, views) = folder(&[("signin.xaml", login("From file")), ("plain.xaml", plain())]);
    let created = Rc::new(RefCell::new(None));
    let into = Rc::clone(&created);
    let first = Cell::new(true);
    HotReload::start(namespaces(), Some(&views), move |tree, reload| {
        if let Ok(view) = reload.result {
            tree.free(view.root);
        }
        if first.replace(false) {
            let built = LoginView::create(tree);
            *into.borrow_mut() = Some(status(tree, built));
        }
    });
    let mut tree = UiTree::new();

    reload(&mut tree, &views, "plain.xaml");

    assert_eq!(created.take().as_deref(), Some("From file"));
}

// A watched view `on_reload` creates while it runs for a reload, whose load fails, is reported to
// it after it returns, not dropped.
#[test]
fn a_report_made_while_on_reload_runs_is_delivered_after_it_returns() {
    let (_root, views) = folder(&[("signin.xaml", login("From file")), ("plain.xaml", plain())]);
    let events = Rc::new(RefCell::new(Vec::new()));
    let logged = Rc::clone(&events);
    let first = Cell::new(true);
    HotReload::start(namespaces(), Some(&views), move |tree, reload| {
        let (file, _) = note(&reload);
        logged.borrow_mut().push(format!("{file} in"));
        if first.replace(false) {
            let _ = LoginView::create(tree);
        }
        logged.borrow_mut().push(format!("{file} out"));
    });
    std::fs::write(views.join("signin.xaml"), with_bad_margin()).expect("a view file");
    let mut tree = UiTree::new();

    reload(&mut tree, &views, "plain.xaml");

    assert_eq!(
        *events.borrow(),
        [
            "plain.xaml in",
            "plain.xaml out",
            "signin.xaml in",
            "signin.xaml out"
        ]
    );
}

// The same for a view built while `on_reload` runs for a report, as at startup: the nested report
// comes after the first returns, in order.
#[test]
fn a_report_made_while_on_reload_reports_is_delivered_after_it_returns() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let events = Rc::new(RefCell::new(Vec::new()));
    let logged = Rc::clone(&events);
    let first = Cell::new(true);
    HotReload::start(namespaces(), Some(&views), move |tree, reload| {
        let (file, _) = note(&reload);
        logged.borrow_mut().push(format!("{file} in"));
        if first.replace(false) {
            let _ = LoginView::create(tree);
        }
        logged.borrow_mut().push(format!("{file} out"));
    });
    std::fs::write(views.join("signin.xaml"), with_bad_margin()).expect("a view file");
    let mut tree = UiTree::new();

    let _ = LoginView::create(&mut tree);

    assert_eq!(
        *events.borrow(),
        [
            "signin.xaml in",
            "signin.xaml out",
            "signin.xaml in",
            "signin.xaml out"
        ]
    );
}

/// A host with no windows that starts the app, then hands it to `script` and returns: `script` may
/// keep the app past the run, as a host whose `run` doesn't block does.
struct Scripted<F> {
    script: F,
}

impl<F: FnOnce(Box<dyn AppHandler>)> Host for Scripted<F> {
    type Error = Infallible;

    fn targets(&self) -> TargetKind {
        TargetKind::Pixels
    }

    fn run(self, mut app: impl AppHandler + 'static) -> Result<(), Infallible> {
        app.started(&mut Idle, Waker::new(|| {}));
        (self.script)(Box::new(app));
        Ok(())
    }
}

/// An app whose build closure calls `build`, then makes an application its root.
fn app_building(build: impl FnOnce(&mut UiTree) + 'static) -> artic::App {
    artic::App::new(move |tree| {
        build(tree);
        Application::new().build(tree)
    })
}

/// Runs an app whose build closure calls `build` on a host that hands it to `script`; the app's
/// runner drops with the app.
fn run_app(
    build: impl FnOnce(&mut UiTree) + 'static,
    script: impl FnOnce(Box<dyn AppHandler>) + 'static,
) {
    artic::run(Scripted { script }, Blank, app_building(build)).expect("the run ends");
}

/// Runs an app whose build closure would call `build`, while another app's runner lives, and checks
/// that the run returns `Error::WakeTaken` without running the build closure or starting the host.
fn assert_run_refused(build: impl FnOnce(&mut UiTree) + 'static) {
    let built = Rc::new(Cell::new(false));
    let ran = Rc::clone(&built);
    let app = app_building(move |tree| {
        ran.set(true);
        build(tree);
    });
    let script = |_: Box<dyn AppHandler>| panic!("the refused app's host started");

    let result = artic::run(Scripted { script }, Blank, app);

    assert!(
        matches!(result, Err(artic::Error::WakeTaken(_))),
        "{result:?}"
    );
    assert!(!built.get(), "the refused app's build closure ran");
}

/// Starts hot reload on `views`, with an `on_reload` that frees the view it loaded and starts hot
/// reload on `views` again, putting what the new service hears of in `restarted`.
fn start_restarting(views: &Path, restarted: Rc<RefCell<Option<Heard>>>) {
    let restart = views.to_path_buf();
    HotReload::start(namespaces(), Some(views), move |tree, reload| {
        if let Ok(view) = reload.result {
            tree.free(view.root);
        }
        *restarted.borrow_mut() = Some(start(&restart));
    });
}

/// Reports the login view under `views` due, as the watcher thread does, and settles `app`.
fn report_login_due(views: &Path, app: &mut dyn AppHandler) {
    report_due(reported_path(views, "signin.xaml"));
    app.woken(&mut Idle);
}

/// Runs another app on the thread, one that doesn't start hot reload: it creates the login view as
/// it builds, then reports the login view under `views` due and settles. Returns what the view's
/// status line says.
fn run_another_app(views: &Path) -> Option<String> {
    let built = Rc::new(RefCell::new(None));
    let into = Rc::clone(&built);
    let views = views.to_path_buf();
    run_app(
        move |tree| {
            let login = LoginView::create(tree);
            *into.borrow_mut() = Some(status(tree, login));
        },
        move |mut app| report_login_due(&views, app.as_mut()),
    );
    built.take()
}

// Hot reload lasts as long as the runner of the app that started it: once that runner drops, a
// later app on the thread that doesn't start it builds the code type compiled, and a save reported
// due while it runs reaches no one.
#[test]
fn hot_reload_ends_with_the_runner_of_the_app_that_started_it() {
    let _turn = wake_turn();
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let started = Rc::new(RefCell::new(None));
    let into = Rc::clone(&started);
    let watched = views.clone();
    run_app(move |_| *into.borrow_mut() = Some(start(&watched)), |_| {});
    let heard = started.take().expect("the first app starts hot reload");

    let built = run_another_app(&views);

    assert_eq!(
        (built.as_deref(), heard.borrow().as_slice()),
        (Some(COMPILED), [].as_slice())
    );
}

// The same for hot reload that the app's `on_reload` restarted: the runner's hold passes to the
// service that replaces the one it held.
#[test]
fn hot_reload_restarted_by_on_reload_ends_with_the_runner() {
    let _turn = wake_turn();
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let restarted = Rc::new(RefCell::new(None));
    let into = Rc::clone(&restarted);
    let watched = views.clone();
    let marked = views.clone();
    run_app(
        move |_| start_restarting(&watched, into),
        move |mut app| report_login_due(&marked, app.as_mut()),
    );
    let heard = restarted.take().expect("on_reload restarts hot reload");

    let built = run_another_app(&views);

    assert_eq!(
        (built.as_deref(), heard.borrow().as_slice()),
        (Some(COMPILED), [].as_slice())
    );
}

/// Runs an app whose build closure calls `build` on a host that keeps it past the run, and returns
/// it: its runner drops when it does.
fn run_kept(build: impl FnOnce(&mut UiTree) + 'static) -> Box<dyn AppHandler> {
    let kept = Rc::new(RefCell::new(None));
    let into = Rc::clone(&kept);
    run_app(build, move |app| *into.borrow_mut() = Some(app));
    kept.take().expect("the host keeps the app")
}

/// Runs an app that starts hot reload on `views` as it builds, kept past the run.
fn run_kept_watching(views: &Path) -> Box<dyn AppHandler> {
    let watched = views.to_path_buf();
    run_kept(move |_| {
        start(&watched);
    })
}

// An app run while another app's runner lives is refused before it builds: the live app's hot
// reload survives the refusal, and the live app's runner still ends it when it drops.
#[test]
fn a_refused_app_leaves_the_live_apps_hot_reload_alone() {
    let _turn = wake_turn();
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let first = run_kept_watching(&views);

    assert_run_refused(|_| {});
    let kept = login_status();
    drop(first);

    assert_eq!(
        (kept.as_str(), login_status().as_str()),
        ("From file", COMPILED)
    );
}

// The same when the live app's `on_reload` started hot reload again while it ran: the new service
// survives the refusal and stays with the runner that held the one it replaced.
#[test]
fn a_refused_app_leaves_hot_reload_restarted_by_on_reload_alone() {
    let _turn = wake_turn();
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let watched = views.clone();
    let mut first = run_kept(move |_| start_restarting(&watched, Rc::default()));
    report_login_due(&views, first.as_mut());

    assert_run_refused(|_| {});
    let kept = login_status();
    drop(first);

    assert_eq!(
        (kept.as_str(), login_status().as_str()),
        ("From file", COMPILED)
    );
}

// A refused app whose build closure would start hot reload on a folder of its own starts none, so
// it neither replaces the live app's service nor takes its hold: the live app's runner ends it.
#[test]
fn a_refused_app_that_would_start_hot_reload_starts_none() {
    let _turn = wake_turn();
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let (_other_root, other) = folder(&[("signin.xaml", login("From the refused app"))]);
    let first = run_kept_watching(&views);

    assert_run_refused(move |_| {
        start(&other);
    });
    let kept = login_status();
    drop(first);

    assert_eq!(
        (kept.as_str(), login_status().as_str()),
        ("From file", COMPILED)
    );
}
