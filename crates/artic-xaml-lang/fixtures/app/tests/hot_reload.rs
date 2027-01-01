// A code type's generated `create` under the facade's hot reload: the service reads each `.xaml`
// file under the watched folder once, maps the code type its `x:Class` names to the file, and
// `create` builds that code type from the file. The files here are the fixture's own views, copied
// into temporary folders and edited, so the code types are `LoginView` and `FixtureApp`.
//
// The tests drive the service's UI-thread side directly, with `testing::report_due` and
// `testing::reload_due`, in place of a runner and a watcher; the watcher and the runner are the
// facade's own tests, but for the service ending with the runner of the app that started it, and
// for the tests that read what a reload swapped in while a real watcher runs, which run apps on a
// host with no windows. A reload swaps each live view of the code type its file names in place.
// Hot reload runs in debug builds only, so the file builds in them alone. The fixture's default
// `hot-reload` feature builds it, so `cargo test -p artic-xaml-compiler-fixture-app` runs it, and
// `--no-default-features` skips it.

#![cfg(debug_assertions)]

mod common;

use artic::UiType as _;
use artic::controls::{StackPanel, TextBlock};
use artic::core::property::Affects;
use artic::core::reactive::live_counts;
use artic::core::testing::wake_turn;
use artic::core::tree::{Handle, LinkError, NodeId, TreeKind, UiTree};
use artic::element::Application;
use artic::render::{Brush, Color, SurfaceId, TargetKind};
use artic::xaml::testing::{
    DEADLINE, Debounce, QUIET, capture_logs, changed_views, failing, logged, recorded, reload_due,
    report_due, reported_path, save, watched_folder, write_in_place, write_rapidly,
};
#[cfg(any(target_os = "linux", target_os = "android"))]
use artic::xaml::testing::{make_unseen_subfolder, report_rescan};
use artic::xaml::{HotReload, Limits, Reload};
use artic_diagnostics::escape_for_display;
use artic_platform::{AppHandler, Clock, Host, HostContext, Waker, WindowDesc, Windows};
use artic_test::doubles::{Blank, Idle, WakeDriven, WakeLoop};
use artic_xaml_compiler_fixture_app::namespaces;
use artic_xaml_compiler_fixture_app::views::app::FixtureApp;
use artic_xaml_compiler_fixture_app::views::login::LoginView;
use artic_xaml_compiler_fixture_docking::Swatches;
use common::{COMPILED, login_status, status};
use log::Level;
use notify::event::{Event, EventKind, Flag};
use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tempfile::TempDir;

const LOGIN: &str = include_str!("../src/views/login.xaml");
const APP: &str = include_str!("../src/views/app.xaml");

/// The login view with a status line that says `status`, so a view built from it shows it.
fn login(status: &str) -> String {
    LOGIN.replace(COMPILED, status)
}

/// The login view with a swatch preset after its text blocks.
fn login_with_preset(colors: &[&str]) -> String {
    let mut preset = String::from("<d:Swatches><d:Swatches.Preset>");
    if colors.is_empty() {
        preset.push_str("<d:Shades/>");
    } else {
        preset.push_str("<d:Shades>");
        for color in colors {
            write!(preset, r#"<SolidColorBrush Color="{color}"/>"#).unwrap();
        }
        preset.push_str("</d:Shades>");
    }
    preset.push_str("</d:Swatches.Preset></d:Swatches></StackPanel>");
    LOGIN
        .replace(
            "<UserControl ",
            r#"<UserControl xmlns:d="https://fixture.example/docking" "#,
        )
        .replace("</StackPanel>", &preset)
}

/// The brushes in the live login view's only swatch preset.
fn preset_brushes(tree: &UiTree, view: Handle<LoginView>) -> Vec<Brush> {
    let mut swatches = tree
        .descendants(TreeKind::Logical, view.id())
        .filter_map(|id| tree.get_as::<Swatches>(id));
    let node = swatches.next().expect("a swatch preset");
    assert!(swatches.next().is_none());
    node.preset.get().brushes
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
/// The temporary root's name holds a line separator, so every path the service logs from it has
/// a character to escape.
fn folder(files: &[(&str, String)]) -> (TempDir, PathBuf) {
    let root = tempfile::Builder::new()
        .prefix("app\u{2028}")
        .tempdir()
        .expect("a temporary folder");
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
/// returned list.
fn start_noting<T: 'static>(views: &Path, note: fn(&Reload) -> T) -> Noted<T> {
    let heard = Noted::default();
    let noted = Rc::clone(&heard);
    HotReload::start(namespaces(), Some(views), move |_, reload| {
        noted.borrow_mut().push(note(&reload));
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

/// The headlines delivered to the callback, rendered against that reload's sources.
fn headlines(reload: &Reload) -> Vec<String> {
    reload
        .result
        .as_ref()
        .err()
        .into_iter()
        .flat_map(|errors| errors.iter())
        .map(|diagnostic| diagnostic.headline(&reload.sources))
        .collect()
}

// A failed save shows the callback's exact headlines and a good save clears the file.
#[test]
fn failing_saves_record_their_headlines_until_fixed() {
    let (_root, views) = folder(&[("card.xaml", plain())]);
    let reports = start_noting(&views, headlines);
    let file = views.join("card.xaml");
    std::fs::write(
        &file,
        "<Border xmlns=\"https://artic.rs/ui\" Odd\u{200d}Name=\"1\"/>",
    )
    .unwrap();
    let mut tree = UiTree::new();
    reload(&mut tree, &views, "card.xaml");
    let lines = failing();
    assert_eq!(lines, reports.borrow()[0]);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains(r"Odd\u{200d}Name"));
    assert!(!lines[0].contains('\u{200d}'));

    std::fs::write(&file, plain()).unwrap();
    reload(&mut tree, &views, "card.xaml");
    assert!(failing().is_empty());
}

// Both a failed create and a later successful create update the record without a save report.
#[test]
fn failing_creates_clear_when_a_later_create_loads() {
    let (_root, views) = folder(&[("login.xaml", login("first"))]);
    let reports = start_noting(&views, headlines);
    let file = views.join("login.xaml");
    std::fs::write(&file, with_bad_margin()).unwrap();
    let mut tree = UiTree::new();
    let _ = LoginView::create(&mut tree);
    assert!(!failing().is_empty());
    assert_eq!(failing(), reports.borrow()[0]);
    std::fs::write(&file, login("fixed")).unwrap();

    let built = LoginView::create(&mut tree);

    assert_eq!(status(&tree, built), "fixed");
    assert!(failing().is_empty());
}

// A file renamed away after becoming due has no remaining diagnostics.
#[test]
fn failing_due_file_clears_when_gone() {
    let (_root, views) = folder(&[("bad.xaml", "<".to_owned())]);
    start(&views);
    let mut tree = UiTree::new();
    reload(&mut tree, &views, "bad.xaml");
    assert!(!failing().is_empty());
    report_due(reported_path(&views, "bad.xaml"));
    std::fs::rename(views.join("bad.xaml"), views.join("saved.txt")).unwrap();

    reload_due(&mut tree);
    assert!(failing().is_empty());
}

// A failure is recorded while its callback is lent out, before queued delivery.
#[test]
fn failing_create_is_visible_before_queued_delivery() {
    let (_root, views) = folder(&[("login.xaml", login("first")), ("plain.xaml", plain())]);
    let calls = Rc::new(Cell::new(0));
    let seen = Rc::clone(&calls);
    HotReload::start(namespaces(), Some(&views), move |tree, _| {
        let n = seen.get();
        seen.set(n + 1);
        if n == 0 {
            let _ = LoginView::create(tree);
            assert_eq!(seen.get(), 1);
            assert!(!failing().is_empty());
        }
    });
    std::fs::write(views.join("login.xaml"), with_bad_margin()).unwrap();

    reload(&mut UiTree::new(), &views, "plain.xaml");
    assert_eq!(calls.get(), 2);
}

// Restarting the service clears the record even when the same folder still has the bad file.
#[test]
fn failing_records_start_empty_after_restart() {
    let (_root, views) = folder(&[("bad.xaml", "<".to_owned())]);
    start(&views);
    reload(&mut UiTree::new(), &views, "bad.xaml");
    assert!(!failing().is_empty());

    start(&views);
    assert!(failing().is_empty());
}

// The link and the real path share a failure record, so fixing through either clears it.
#[cfg(unix)]
#[test]
fn failing_links_refer_to_one_file() {
    let (_root, views) = folder_with_a_link("real.xaml", "alias.xaml");
    start(&views);
    let mut tree = UiTree::new();
    std::fs::write(views.join("real.xaml"), with_bad_margin()).unwrap();
    reload(&mut tree, &views, "alias.xaml");
    let count = failing().len();
    assert!(count > 0);
    reload(&mut tree, &views, "real.xaml");
    assert_eq!(failing().len(), count);

    std::fs::write(views.join("real.xaml"), login("fixed")).unwrap();
    reload(&mut tree, &views, "alias.xaml");
    assert!(failing().is_empty());
}

/// Builds a view with one unknown attribute per requested diagnostic.
fn invalid_attributes(count: usize) -> String {
    let attributes: String = (0..count).map(|i| format!(" Unknown{i}=\"1\"")).collect();
    format!("<Border xmlns=\"https://artic.rs/ui\"{attributes}/>")
}

/// Leaves the root open after one error per child so a test can choose how parsing stops.
fn invalid_spaces(count: usize) -> String {
    let children = r#"<Border xml:space="x"/>"#.repeat(count);
    format!(r#"<Border xmlns="https://artic.rs/ui">{children}"#)
}

/// Checks that a single failing file shows the callback's report in full.
fn failure_lines_for(source: String) -> Vec<String> {
    let (_root, views) = folder(&[("bad.xaml", source)]);
    let reports = start_noting(&views, headlines);
    reload(&mut UiTree::new(), &views, "bad.xaml");
    let lines = failing();
    assert_eq!(lines, reports.borrow()[0]);
    lines
}

// All twenty headlines fit without a summary.
#[test]
fn failing_lines_at_the_cap_show_every_headline() {
    let lines = failure_lines_for(invalid_attributes(20));
    assert_eq!(lines.len(), 20);
    assert!(lines[19].ends_with("`Border` has no property `Unknown19`"));
}

// The loader writes a singular summary for the first excess attribute.
#[test]
fn failing_lines_keep_the_singular_summary() {
    let lines = failure_lines_for(invalid_attributes(21));
    assert_eq!(lines.len(), 21);
    assert!(lines[20].ends_with("1 more problem not shown"));
}

// The callback and the overlay get the same twenty problems and the loader's summary.
#[test]
fn failing_lines_keep_the_loader_summary() {
    let lines = failure_lines_for(invalid_attributes(150));
    assert_eq!(lines.len(), 21);
    assert!(lines[20].ends_with("130 more problems not shown"));
}

// The parser's stop explains why it did not read the rest of the file.
#[test]
fn failing_lines_keep_the_recoverable_stop() {
    let lines = failure_lines_for(invalid_spaces(21) + "</Border>");
    assert_eq!(lines.len(), 21);
    assert!(lines[20].ends_with("too many errors; parsing stopped after 20"));
}

// A displaced error gets its summary before the fatal error.
#[test]
fn failing_lines_keep_the_fatal_stop_last() {
    let lines = failure_lines_for(invalid_spaces(20));
    assert_eq!(lines.len(), 21);
    for line in &lines[..19] {
        assert!(line.ends_with("`xml:space` must be `default` or `preserve`"));
    }
    assert!(lines[19].ends_with("at least 1 more problem not shown"));
    assert!(lines[20].ends_with("`<Border>` is never closed"));
}

// Saving the same failure again brings that file back into full view.
#[test]
fn failing_lines_show_the_last_save_in_full() {
    let (_root, views) = folder(&[
        ("a.xaml", invalid_attributes(4)),
        ("b.xaml", invalid_attributes(150)),
    ]);
    let reports = start_noting(&views, headlines);
    let mut tree = UiTree::new();
    reload(&mut tree, &views, "a.xaml");
    reload(&mut tree, &views, "b.xaml");

    let lines = failing();
    assert_eq!(lines.len(), 22);
    assert_eq!(lines[..21], reports.borrow()[1]);
    assert_eq!(lines[21], reports.borrow()[0][0]);

    reload(&mut tree, &views, "a.xaml");

    let lines = failing();
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[..4], reports.borrow()[0]);
    assert_eq!(lines[4], reports.borrow()[1][0]);
}

/// Checks that one file appears in full and the other contributes just its first headline.
fn assert_pair(full: &[String], other: &[String]) {
    let lines = failing();
    assert_eq!(lines.len(), full.len() + 1);
    assert_eq!(lines[..full.len()], *full);
    assert_eq!(lines.last(), other.first());
}

/// Two files that fail independently, one on save and the other on create.
fn broken_card_and_login() -> (TempDir, PathBuf) {
    folder(&[
        ("a.xaml", invalid_attributes(4)),
        ("login.xaml", with_bad_margin()),
    ])
}

// A first failed create cannot displace a file that failed on save.
#[test]
fn failing_lines_keep_a_save_ahead_of_a_first_create() {
    let (_root, views) = broken_card_and_login();
    let reports = start_noting(&views, headlines);
    let mut tree = UiTree::new();
    reload(&mut tree, &views, "a.xaml");
    let _ = LoginView::create(&mut tree);

    assert_eq!(reports.borrow()[0].len(), 4);
    assert_pair(&reports.borrow()[0], &reports.borrow()[1]);

    reload(&mut tree, &views, "login.xaml");
    let _ = LoginView::create(&mut tree);
    assert_pair(&reports.borrow()[3], &reports.borrow()[0]);
}

// A repeated create refreshes the headline without taking priority over a later save.
#[test]
fn failing_lines_keep_a_save_ahead_of_a_repeated_create() {
    let (_root, views) = broken_card_and_login();
    let reports = start_noting(&views, headlines);
    let mut tree = UiTree::new();
    let _ = LoginView::create(&mut tree);
    reload(&mut tree, &views, "a.xaml");
    assert_pair(&reports.borrow()[1], &reports.borrow()[0]);

    std::fs::write(views.join("login.xaml"), with_many_problems()).unwrap();
    let _ = LoginView::create(&mut tree);

    let reports = reports.borrow();
    assert_ne!(reports[0][0], reports[2][0]);
    assert_pair(&reports[1], &reports[2]);
}

// Without a failed save, the most recent first create wins until the next save.
#[test]
fn failing_lines_order_creates_by_the_first_failure() {
    let (_root, views) = folder(&[
        ("login.xaml", with_many_problems()),
        ("app.xaml", APP.replace("Title=", "Unknown=")),
    ]);
    let reports = start_noting(&views, headlines);
    let mut tree = UiTree::new();
    let _ = LoginView::create(&mut tree);
    let _ = FixtureApp::create(&mut tree);
    assert_pair(&reports.borrow()[1], &reports.borrow()[0]);
    let _ = LoginView::create(&mut tree);
    assert_pair(&reports.borrow()[1], &reports.borrow()[2]);

    reload(&mut tree, &views, "login.xaml");
    let _ = FixtureApp::create(&mut tree);
    assert_pair(&reports.borrow()[3], &reports.borrow()[4]);
}

// Four earlier files get one headline each, then the number of files still out of view.
#[test]
fn failing_lines_limit_other_files_in_path_order() {
    let names = [
        "f1.xaml", "f2.xaml", "f3.xaml", "f4.xaml", "f5.xaml", "f6.xaml", "f7.xaml",
    ];
    let (_root, views) = folder(&names.map(|name| (name, invalid_attributes(2))));
    let reports = start_noting(&views, headlines);
    let mut tree = UiTree::new();
    for name in &names[..6] {
        reload(&mut tree, &views, name);
    }
    assert_eq!(failing().last().unwrap(), "and 1 more file with problems");

    reload(&mut tree, &views, names[6]);

    let lines = failing();
    let reports = reports.borrow();
    assert_eq!(lines.len(), 7);
    assert_eq!(lines[..2], reports[6]);
    for i in 0..4 {
        assert_eq!(lines[i + 2], reports[i][0]);
    }
    assert_eq!(lines[6], "and 2 more files with problems");
}

// Fixing the most recent failure promotes the previous one.
#[test]
fn failing_lines_promote_the_next_most_recent_failure() {
    let names = ["a.xaml", "b.xaml", "c.xaml"];
    let (_root, views) = folder(&names.map(|name| (name, invalid_attributes(2))));
    let reports = start_noting(&views, headlines);
    let mut tree = UiTree::new();
    for name in names {
        reload(&mut tree, &views, name);
    }
    assert_eq!(failing()[..2], reports.borrow()[2]);

    std::fs::write(views.join("c.xaml"), plain()).unwrap();
    reload(&mut tree, &views, "c.xaml");

    let lines = failing();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[..2], reports.borrow()[1]);
    assert_eq!(lines[2], reports.borrow()[0][0]);
}

// Hot reload sees the same hidden static items as compiled views.
#[test]
fn a_hidden_static_item_loads_under_hot_reload() {
    let source = LOGIN.replace(
        r#"Spacing="8""#,
        r#"Spacing="{x:Static artic_xaml_compiler_fixture_controls::PRIVATE}""#,
    );
    let (_root, views) = folder(&[("login.xaml", source)]);
    start(&views);
    let mut tree = UiTree::new();
    let built = LoginView::create(&mut tree);
    let panel = tree
        .children(TreeKind::Logical, built.id())
        .next()
        .expect("the panel in the login view");
    assert_eq!(
        tree.get_as::<StackPanel>(panel).unwrap().spacing.get(),
        48.0
    );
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

// A view created in each of many fresh trees, which all hand out the same first ids, is recorded
// once: the service assumes the app's one tree, and holds each live id once.
#[test]
fn the_service_records_each_view_once() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    start(&views);

    for _ in 0..100 {
        let mut tree = UiTree::new();
        let _ = LoginView::create(&mut tree);
    }

    assert_eq!(recorded::<LoginView>(), 1);
}

// A recorded id that names a text block in the app's tree leaves the real login view free to swap.
#[test]
fn a_recorded_id_of_another_type_does_not_block_reload() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let (scratch_id, nodes) = {
        let mut scratch = UiTree::new();
        let view = LoginView::create(&mut scratch);
        (view.id(), scratch.len())
    };

    let mut tree = UiTree::new();
    for _ in 0..nodes {
        let _ = TextBlock::new().build(&mut tree);
    }
    assert!(tree.contains(scratch_id));
    assert!(tree.get_as::<LoginView>(scratch_id).is_none());
    let view = LoginView::create(&mut tree);
    let count = recorded::<LoginView>();

    std::fs::write(views.join("signin.xaml"), login("Reloaded")).expect("a view file");
    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(count, 1, "reloads: {:?}", swaps.borrow());
    assert_eq!(*swaps.borrow(), [Some(vec![view.id()])]);
    assert_eq!(status(&tree, view), "Reloaded");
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
fn assert_failed_view_reported(content: impl AsRef<[u8]>) -> Reload {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = Rc::new(Cell::new(None));
    let reported = Rc::clone(&heard);
    HotReload::start(namespaces(), Some(&views), move |_, reload| {
        assert!(reported.replace(Some(reload)).is_none());
    });
    std::fs::write(views.join("signin.xaml"), content).expect("a view file");
    let mut tree = UiTree::new();

    let built = LoginView::create(&mut tree);

    assert_eq!(status(&tree, built), COMPILED);
    assert_eq!(tree.len(), 5);
    let reload = heard.take().expect("a failed load");
    assert_eq!(note(&reload), ("signin.xaml".to_owned(), false));
    assert_eq!(reload.file, reported_path(&views, "signin.xaml"));
    reload
}

// A mapped file that grows beyond the limit leaves an empty source when the view is created.
#[test]
fn an_oversized_view_at_creation_leaves_an_empty_source() {
    let max = Limits::default().max_size();
    let reload = assert_failed_view_reported("x".repeat(max + 1));

    let errors = reload.result.expect_err("over the limit");
    assert_eq!(errors.len(), 1);
    let error = errors.iter().next().expect("one error");
    assert_eq!(
        error.message,
        format!("the file is more than the limit of {max} bytes")
    );
    let source = reload.sources.get(error.span.source);
    assert_eq!(source.path(), reload.file);
    assert!(source.text().is_empty());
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
        "this view names the code type `{}`, not `{}`",
        FixtureApp::TYPE_INFO.rust_path,
        LoginView::TYPE_INFO.rust_path
    );
    assert_eq!(
        *heard.borrow(),
        [("signin.xaml".to_owned(), vec![mismatch])]
    );
    let app = FixtureApp::create(&mut tree);
    assert_eq!(greeting(&tree, app), "From file");
}

/// Saves a login view with an unknown code type and checks the whole report without a live view.
fn assert_unregistered_reload(view: &str, other: &[&str]) {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start_noting(&views, problems);
    let unknown = "app::views::AnotherView";
    let view = view.replace(LoginView::TYPE_INFO.rust_path, unknown);
    std::fs::write(views.join("signin.xaml"), view).expect("a view file");
    let mut tree = UiTree::new();

    reload(&mut tree, &views, "signin.xaml");

    let mut expected = vec![format!("`{unknown}` isn't a registered type")];
    expected.extend(other.iter().map(|message| (*message).to_owned()));
    assert_eq!(*heard.borrow(), [("signin.xaml".to_owned(), expected)]);
    assert!(tree.is_empty());
}

// Saving a view with an unknown code type reports the missing registration for that file.
#[test]
fn a_save_naming_an_unregistered_code_type_reports_it() {
    assert_unregistered_reload(&login("From file"), &[]);
}

// A missing registration and a later unknown child property appear together in source order.
#[test]
fn a_save_naming_an_unregistered_code_type_reports_its_other_problems() {
    let view = login("From file").replace("Spacing=", "Unknown=");
    assert_unregistered_reload(&view, &["`StackPanel` has no property `Unknown`"]);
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
// from the file again, and swaps the view built compiled while it was gone; only that reload is
// reported.
#[test]
fn a_removed_view_written_again_builds_from_it() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start(&views);
    let mut tree = UiTree::new();
    let removed = remove_and_write_again(&mut tree, &views, "Again");

    reload(&mut tree, &views, "signin.xaml");
    let again = LoginView::create(&mut tree);

    assert_eq!(status(&tree, removed), "Again");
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

// A save that makes a file name another code type moves it: the reload swaps the live views of the
// code type the file builds now, the old code type builds compiled, and the new one builds from the
// file.
#[test]
fn a_reloaded_view_that_names_another_code_type_moves_the_map() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let live = FixtureApp::create(&mut tree);
    std::fs::write(views.join("signin.xaml"), app("From file")).expect("a view file");

    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(
        *swaps.borrow(),
        [Some(vec![live.id()])],
        "the reload swaps the app's code type"
    );
    assert_eq!(greeting(&tree, live), "From file");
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

// Two files that name one code type are not guessed between: the service warns, naming both with
// their paths escaped, and the code type builds compiled until one of them changes to another code
// type or goes.
#[test]
fn two_files_naming_one_code_type_build_it_compiled() {
    capture_logs();
    let (_root, views) = folder(&[("one.xaml", login("One")), ("two.xaml", login("Two"))]);
    let heard = start(&views);
    let mut tree = UiTree::new();

    let both = LoginView::create(&mut tree);

    assert_eq!(status(&tree, both), COMPILED);
    let [one, two] = ["one.xaml", "two.xaml"].map(|name| {
        let path = std::fs::canonicalize(views.join(name)).expect("a view file");
        escape_for_display(&path.to_string_lossy()).into_owned()
    });
    let lines = logged();
    assert!(lines.iter().all(|(_, line)| !line.contains('\u{2028}')));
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

/// The roots each reload `on_reload` heard of swapped, or `None` for one that failed.
type Swaps = Noted<Option<Vec<NodeId>>>;

/// Starts hot reload on `views`, noting the roots each reload swapped, or `None` when it failed.
fn start_swapping(views: &Path) -> Swaps {
    start_noting(views, |reload| reload.result.clone().ok())
}

/// A stack panel holding a text block, `view` and another text block, in `tree`: the panel and its
/// children's ids, in order.
fn between_blocks(tree: &mut UiTree, view: NodeId) -> (NodeId, Vec<NodeId>) {
    let panel = StackPanel::new().build(tree).id();
    let first = TextBlock::new().text("First").build(tree).id();
    let last = TextBlock::new().text("Last").build(tree).id();
    for child in [first, view, last] {
        tree.link_both(panel, None, child)
            .expect("a child of the panel");
    }
    (panel, vec![first, view, last])
}

// A save swaps a live view in place: the handle `create` returned still names the view's node,
// whose named handles now point at the file's new nodes, so its status reads the new text, and text
// code set on the old status node is gone, rebuilt from the file. The tree has a frame to draw, and
// the view's node needs layout.
#[test]
fn swap_updates_named_handles() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let view = LoginView::create(&mut tree);
    let old = view.get(&tree).status();
    old.get(&tree).text.set("Typed".to_owned());
    let _ = tree.take_pending();
    tree.clear_dirty(view.id(), Affects::LAYOUT | Affects::RENDER);
    std::fs::write(views.join("signin.xaml"), login("Reloaded")).expect("a view file");

    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(*swaps.borrow(), [Some(vec![view.id()])]);
    assert_eq!(status(&tree, view), "Reloaded");
    assert_ne!(view.get(&tree).status().id(), old.id());
    assert!(!tree.contains(old.id()));
    assert!(tree.take_pending());
    assert!(tree.dirty(view.id()).contains(Affects::LAYOUT));
}

// A reload replaces the preset's brushes and keeps the last good preset on a failed save.
#[test]
fn a_reload_replaces_a_value_collection_and_keeps_the_last_good_one() {
    let (_root, views) = folder(&[("signin.xaml", login_with_preset(&["#FF0000"]))]);
    let heard = start_noting(&views, problems);
    let mut tree = UiTree::new();
    let view = LoginView::create(&mut tree);
    let red_and_blue = [
        Brush::from(Color::rgb(255, 0, 0)),
        Brush::from(Color::rgb(0, 0, 255)),
    ];
    assert_eq!(preset_brushes(&tree, view), red_and_blue[..1]);

    let mut reload_preset = |colors: &[&str], errors: Vec<String>| {
        std::fs::write(views.join("signin.xaml"), login_with_preset(colors)).expect("a view file");
        reload(&mut tree, &views, "signin.xaml");
        assert_eq!(heard.take(), [("signin.xaml".to_owned(), errors)]);
        preset_brushes(&tree, view)
    };

    assert_eq!(reload_preset(&["#FF0000", "#0000FF"], vec![]), red_and_blue);
    assert_eq!(
        reload_preset(
            &["#FF0000", "#0000FF", "#FFFFFF"],
            vec!["`Shades` holds more than 2 items".to_owned()],
        ),
        red_and_blue
    );
    assert_eq!(reload_preset(&["#0000FF"], vec![]), red_and_blue[1..]);
    assert_eq!(
        reload_preset(&[], vec![]),
        [Brush::from(Color::rgb(0, 255, 0))]
    );
}

// A swap leaves as many nodes and reactive nodes as there were: the old content is freed with
// everything it held.
#[test]
fn swap_disposes_old_scope() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let view = LoginView::create(&mut tree);
    let before = (tree.len(), live_counts());
    std::fs::write(views.join("signin.xaml"), login("Reloaded")).expect("a view file");

    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(*swaps.borrow(), [Some(vec![view.id()])]);
    assert_eq!((tree.len(), live_counts()), before);
}

// A save that leaves the file unreadable, here bytes that aren't UTF-8, fails the reload with the
// read error, and the live view keeps its content.
#[test]
fn a_reload_of_an_unreadable_file_changes_no_view() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start_noting(&views, problems);
    let mut tree = UiTree::new();
    let view = LoginView::create(&mut tree);
    let before = (tree.len(), live_counts());
    let file = views.join("signin.xaml");
    std::fs::write(&file, [0xff, 0xfe]).expect("a view file");
    let error = std::fs::read_to_string(&file).expect_err("bytes that aren't UTF-8");

    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(
        *heard.borrow(),
        [(
            "signin.xaml".to_owned(),
            vec![format!("the view can't be read: {error}")]
        )]
    );
    assert_eq!(status(&tree, view), "From file");
    assert_eq!((tree.len(), live_counts()), before);
}

// A swapped view keeps its place among its siblings, and they keep their ids.
#[test]
fn swap_keeps_sibling_ids() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let view = LoginView::create(&mut tree);
    let (panel, children) = between_blocks(&mut tree, view.id());
    std::fs::write(views.join("signin.xaml"), login("Reloaded")).expect("a view file");

    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(*swaps.borrow(), [Some(vec![view.id()])]);
    for tree_kind in [TreeKind::Logical, TreeKind::Visual] {
        assert_eq!(
            tree.children(tree_kind, panel).collect::<Vec<_>>(),
            children
        );
    }
}

// A swapped view keeps its node: the handle `create` returned still resolves, and the code type's
// own fields keep what code set on them.
#[test]
fn swap_keeps_the_view_node() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let view = LoginView::create(&mut tree);
    view.get_mut(&mut tree).attempts = 3;
    std::fs::write(views.join("signin.xaml"), login("Reloaded")).expect("a view file");

    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(*swaps.borrow(), [Some(vec![view.id()])]);
    assert_eq!(view.get(&tree).attempts, 3);
}

// A reload that fails leaves the tree as it was: the view, its content, its siblings and the counts
// of nodes and reactive nodes, and `on_reload` hears of the failure.
#[test]
fn a_failed_reload_leaves_the_tree_unchanged() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let view = LoginView::create(&mut tree);
    let (panel, children) = between_blocks(&mut tree, view.id());
    let content = |tree: &UiTree| {
        tree.descendants(TreeKind::Logical, view.id())
            .collect::<Vec<_>>()
    };
    let before = (tree.len(), live_counts(), content(&tree));
    std::fs::write(views.join("signin.xaml"), with_bad_margin()).expect("a view file");

    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(*swaps.borrow(), [None]);
    assert_eq!((tree.len(), live_counts(), content(&tree)), before);
    assert_eq!(
        tree.children(TreeKind::Logical, panel).collect::<Vec<_>>(),
        children
    );
    assert_eq!(status(&tree, view), "From file");
}

/// A login view with more unknown root properties than the report keeps.
fn with_many_problems() -> String {
    let mut properties = String::new();
    for i in 0..150 {
        write!(properties, r#" Unknown{i}="1""#).unwrap();
    }
    LOGIN.replace(r#"Margin="16""#, &properties)
}

/// Checks every retained property and the summary, before any live view's own problem.
fn assert_capped(messages: &[String]) {
    for (i, message) in messages[..20].iter().enumerate() {
        assert_eq!(
            message,
            &format!("`UserControl` has no property `Unknown{i}`")
        );
    }
    assert_eq!(messages[20], "130 more problems not shown");
}

// Even without a live view the file's problems share the hot reload cap.
#[test]
fn a_reload_without_a_live_view_caps_the_file_problems() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start_noting(&views, problems);
    let mut tree = UiTree::new();
    std::fs::write(views.join("signin.xaml"), with_many_problems()).expect("a view file");

    reload(&mut tree, &views, "signin.xaml");

    let heard = heard.borrow();
    assert_eq!(heard.len(), 1);
    let messages = &heard[0].1;
    assert_eq!(messages.len(), 21);
    assert_capped(messages);
    assert!(tree.is_empty());
}

/// Reloads a file while one of two live views cannot take it. Neither view may change.
fn reload_with_bad_view(source: String) -> Vec<String> {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let heard = start_noting(&views, problems);
    let mut tree = UiTree::new();
    let [fine, stray_in] = outer_then_inner(&mut tree);
    let stray = TextBlock::new().build(&mut tree).id();
    tree.link(TreeKind::Logical, stray_in.id(), None, stray)
        .unwrap();
    let handles = |tree: &UiTree| [fine, stray_in].map(|view| view.get(tree).status().id());
    let before = (tree.len(), live_counts(), handles(&tree));
    std::fs::write(views.join("signin.xaml"), source).expect("a view file");

    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(
        [status(&tree, fine), status(&tree, stray_in)],
        ["From file", "From file"]
    );
    assert_eq!((tree.len(), live_counts(), handles(&tree)), before);
    let mut heard = heard.borrow_mut();
    assert_eq!(heard.len(), 1);
    let (file, messages) = heard.pop().unwrap();
    assert_eq!(file, "signin.xaml");
    messages
}

// A clean file reports only the second view's refusal and leaves both views intact.
#[test]
fn a_second_live_view_that_refuses_changes_neither_view() {
    let messages = reload_with_bad_view(login("Reloaded"));
    assert_eq!(
        messages,
        ["the node to build the view into holds different logical and visual children"]
    );
}

// A live view's own refusal follows the file's summary.
#[test]
fn a_reload_appends_the_view_problem_after_the_capped_file_problems() {
    let messages = reload_with_bad_view(with_many_problems());
    assert_eq!(messages.len(), 22);
    assert_capped(&messages);
    assert_eq!(
        messages[21],
        "the node to build the view into holds different logical and visual children"
    );
}

// A failed reload reports the file's problems before the reason a live view cannot take it.
#[test]
fn a_bad_file_and_a_bad_view_report_both_problems_without_changing_either_view() {
    let messages = reload_with_bad_view(with_bad_margin());
    let margin =
        r#"invalid Thickness 'wide': 'wide' is not a number; expected "4", "4,8" or "1,2,3,4""#;
    let children = "the node to build the view into holds different logical and visual children";
    assert_eq!(messages, [margin, children]);
}

// Every live view of the code type swaps, in the order `create` built them.
#[test]
fn every_live_view_of_the_code_type_swaps() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let first = LoginView::create(&mut tree);
    let second = LoginView::create(&mut tree);
    std::fs::write(views.join("signin.xaml"), login("Reloaded")).expect("a view file");

    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(*swaps.borrow(), [Some(vec![first.id(), second.id()])]);
    assert_eq!(
        [status(&tree, first), status(&tree, second)],
        ["Reloaded", "Reloaded"]
    );
}

/// Creates two login views in `tree`, the outer one first: the outer view and the inner one.
fn outer_then_inner(tree: &mut UiTree) -> [Handle<LoginView>; 2] {
    let outer = LoginView::create(tree);
    [outer, LoginView::create(tree)]
}

/// Creates two login views in `tree`, the inner one first: the outer view and the inner one.
fn inner_then_outer(tree: &mut UiTree) -> [Handle<LoginView>; 2] {
    let inner = LoginView::create(tree);
    [LoginView::create(tree), inner]
}

/// Puts `inner` in `panel` in both trees, as a panel's children are.
fn in_both_trees(tree: &mut UiTree, panel: NodeId, inner: NodeId) {
    tree.link_both(panel, None, inner)
        .expect("the inner view in the panel");
}

/// Puts `inner` in `panel` in the visual tree only, as a template part is.
fn in_the_visual_tree(tree: &mut UiTree, panel: NodeId, inner: NodeId) {
    tree.link(TreeKind::Visual, panel, None, inner)
        .expect("the inner view in the panel's visual tree");
}

/// Puts `inner` under a block that is a logical child of `panel`, linked to the block in the visual
/// tree only: a chain that changes trees.
fn through_both_trees(tree: &mut UiTree, panel: NodeId, inner: NodeId) {
    let block = TextBlock::new().build(tree).id();
    tree.link(TreeKind::Logical, panel, None, block)
        .expect("the block in the panel's logical tree");
    tree.link(TreeKind::Visual, block, None, inner)
        .expect("the inner view in the block's visual tree");
}

/// Creates two login views with `create`, which returns the outer and the inner, puts the inner one
/// in the outer one's panel with `nest`, as code may, and reloads their file: checks that the
/// reload returns and swaps the outer view alone, whose swap frees the inner one with its old
/// content, and logs the inner one as skipped exactly once at debug level with the escaped path.
fn assert_a_view_inside_another_is_skipped(
    create: fn(&mut UiTree) -> [Handle<LoginView>; 2],
    nest: fn(&mut UiTree, NodeId, NodeId),
) {
    capture_logs();
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let [outer, inner] = create(&mut tree);
    let panel = login_panel(&tree, outer);
    nest(&mut tree, panel, inner.id());
    std::fs::write(views.join("signin.xaml"), login("Reloaded")).expect("a view file");

    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(*swaps.borrow(), [Some(vec![outer.id()])]);
    assert!(!tree.contains(inner.id()));
    assert_eq!(status(&tree, outer), "Reloaded");
    let skipped = format!(
        "skipped a view of `{}` that the swap of {} frees with another view's content",
        LoginView::TYPE_INFO.rust_path,
        escape_for_display(&reported_path(&views, "signin.xaml").to_string_lossy())
    );
    let lines = logged();
    assert!(
        lines
            .iter()
            .filter(|(_, text)| text.starts_with("skipped a view of"))
            .eq([&(Level::Debug, skipped)]),
        "{lines:?}"
    );
    assert!(lines.iter().all(|(_, line)| !line.contains('\u{2028}')));
}

// A view that code put inside another view of the same code type, created after it, isn't swapped:
// the outer view's swap frees it with its old content.
#[test]
fn a_view_inside_another_of_its_type_is_skipped() {
    assert_a_view_inside_another_is_skipped(outer_then_inner, in_both_trees);
}

// The same for an inner view created before the outer one, which the reload would reach first: it
// isn't built into and then freed, nor listed among the views swapped.
#[test]
fn a_view_inside_another_created_after_it_is_skipped() {
    assert_a_view_inside_another_is_skipped(inner_then_outer, in_both_trees);
}

/// The panel that holds a login view's content.
fn login_panel(tree: &UiTree, view: Handle<LoginView>) -> NodeId {
    tree.children(TreeKind::Logical, view.id())
        .next()
        .expect("the view's panel")
}

// Linking a view below its own logical content in the visual tree fails before its next swap.
#[test]
fn a_view_cannot_be_linked_into_its_own_content() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let view = LoginView::create(&mut tree);
    let panel = login_panel(&tree, view);
    let part = TextBlock::new().build(&mut tree).id();
    tree.link(TreeKind::Logical, panel, None, part).unwrap();
    let before = tree.structure_generation();

    assert_eq!(
        tree.link(TreeKind::Visual, part, None, view.id()),
        Err(LinkError::Cycle {
            tree: TreeKind::Visual,
            parent: part,
            child: view.id()
        })
    );
    assert_eq!(tree.structure_generation(), before);
    assert_eq!(tree.parent(TreeKind::Visual, view.id()), None);

    std::fs::write(views.join("signin.xaml"), login("Reloaded")).expect("a view file");
    reload(&mut tree, &views, "signin.xaml");
    assert_eq!(*swaps.borrow(), [Some(vec![view.id()])]);
    assert_eq!(status(&tree, view), "Reloaded");
}

// Refusing the second link leaves the outer view free to swap its nested view with its content.
#[test]
fn two_views_cannot_be_linked_into_each_other() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let [outer, inner] = inner_then_outer(&mut tree);
    let inner_panel = login_panel(&tree, inner);
    let outer_panel = login_panel(&tree, outer);
    tree.link(TreeKind::Logical, outer_panel, None, inner.id())
        .unwrap();
    let before = tree.structure_generation();

    assert_eq!(
        tree.link(TreeKind::Visual, inner_panel, None, outer.id()),
        Err(LinkError::Cycle {
            tree: TreeKind::Visual,
            parent: inner_panel,
            child: outer.id()
        })
    );
    assert_eq!(tree.structure_generation(), before);

    std::fs::write(views.join("signin.xaml"), login("Reloaded")).expect("a view file");
    reload(&mut tree, &views, "signin.xaml");
    assert_eq!(*swaps.borrow(), [Some(vec![outer.id()])]);
    assert_eq!(status(&tree, outer), "Reloaded");
    assert!(!tree.contains(inner.id()));
}

// Both views swap when their panels share a descendant through different trees.
#[test]
fn two_views_sharing_a_descendant_through_different_trees_both_swap() {
    capture_logs();
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let [first, second] = outer_then_inner(&mut tree);
    let [first_panel, second_panel] = [first, second].map(|view| login_panel(&tree, view));
    let shared = TextBlock::new().build(&mut tree).id();
    tree.link(TreeKind::Logical, first_panel, None, shared)
        .unwrap();
    tree.link(TreeKind::Visual, second_panel, None, shared)
        .unwrap();
    for (view, other) in [(first, second), (second, first)] {
        let subtree = tree.subtree(view.id());
        assert!(subtree.contains(&shared));
        assert!(!subtree.contains(&other.id()));
    }

    std::fs::write(views.join("signin.xaml"), login("Reloaded")).expect("a view file");
    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(*swaps.borrow(), [Some(vec![first.id(), second.id()])]);
    assert_eq!(status(&tree, first), "Reloaded");
    assert_eq!(status(&tree, second), "Reloaded");
    assert!(!tree.contains(shared));
    let lines = logged();
    assert!(
        !lines
            .iter()
            .any(|(level, text)| *level == Level::Debug && text.starts_with("skipped a view of")),
        "{lines:?}"
    );
}

// The same for a view inside another in the visual tree only, which the outer view's swap frees
// too, created after the outer view.
#[test]
fn a_view_inside_another_in_the_visual_tree_only_is_skipped() {
    assert_a_view_inside_another_is_skipped(outer_then_inner, in_the_visual_tree);
}

// The same, created before the outer view.
#[test]
fn a_view_inside_another_in_the_visual_tree_only_created_first_is_skipped() {
    assert_a_view_inside_another_is_skipped(inner_then_outer, in_the_visual_tree);
}

// The same for a view inside another through a chain that changes trees, created after the outer
// view.
#[test]
fn a_view_inside_another_through_both_trees_is_skipped() {
    assert_a_view_inside_another_is_skipped(outer_then_inner, through_both_trees);
}

// The same, created before the outer view.
#[test]
fn a_view_inside_another_through_both_trees_created_first_is_skipped() {
    assert_a_view_inside_another_is_skipped(inner_then_outer, through_both_trees);
}

// A file that is one of two naming a code type swaps nothing, as the code type builds compiled: its
// views keep their content, and `on_reload` hears that it loaded.
#[test]
fn a_file_another_file_also_names_swaps_nothing() {
    let (_root, views) = folder(&[("one.xaml", login("One")), ("two.xaml", login("Two"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let view = LoginView::create(&mut tree);
    std::fs::write(views.join("one.xaml"), login("Reloaded")).expect("a view file");

    reload(&mut tree, &views, "one.xaml");

    assert_eq!(*swaps.borrow(), [Some(Vec::new())]);
    assert_eq!(status(&tree, view), COMPILED);
}

// A file whose code type has no live view loads and is freed: it swaps nothing and leaves no node.
#[test]
fn a_file_with_no_live_view_swaps_nothing() {
    let (_root, views) = folder(&[("signin.xaml", login("From file"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let view = LoginView::create(&mut tree);
    tree.free(view.id());

    reload(&mut tree, &views, "signin.xaml");

    assert_eq!(*swaps.borrow(), [Some(Vec::new())]);
    assert!(tree.is_empty());
}

// A view at the root of the tree, an application, swaps too: its windows are rebuilt from the file.
#[test]
fn an_application_at_the_root_swaps() {
    let (_root, views) = folder(&[("app.xaml", app("Hello"))]);
    let swaps = start_swapping(&views);
    let mut tree = UiTree::new();
    let fixture = FixtureApp::create(&mut tree);
    std::fs::write(views.join("app.xaml"), app("Reloaded")).expect("a view file");

    reload(&mut tree, &views, "app.xaml");

    assert_eq!(*swaps.borrow(), [Some(vec![fixture.id()])]);
    assert_eq!(greeting(&tree, fixture), "Reloaded");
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
    HotReload::start(namespaces(), Some(&views), move |tree, _| {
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

/// A check made in the runner's hook after hot reload has handled the host call.
type Visit = Box<dyn FnOnce(&mut UiTree, Handle<FixtureApp>)>;

/// A windowless fixture app with editable views and a hook for inspecting reloads.
struct OverlayApp {
    app: Box<dyn AppHandler>,
    visit: Rc<RefCell<Option<Visit>>>,
    views: PathBuf,
}

impl OverlayApp {
    /// Writes the view and marks it due for reload.
    fn save(&self, name: &str, content: &str) {
        std::fs::write(self.views.join(name), content).expect("a fixture view");
        report_due(reported_path(&self.views, name));
    }

    /// Runs the check after the next drain and returns its result.
    fn inspect<T: 'static>(
        &mut self,
        check: impl FnOnce(&mut UiTree, Handle<FixtureApp>) -> T + 'static,
    ) -> T {
        let result = Rc::new(RefCell::new(None));
        let checked = Rc::clone(&result);
        *self.visit.borrow_mut() = Some(Box::new(move |tree, app| {
            checked.replace(Some(check(tree, app)));
        }));
        self.app.woken(&mut Idle);
        result.take().expect("the hook checked the tree")
    }
}

/// Drives the reload hook on a windowless host. Saving restart.xaml restarts it in the callback.
fn run_overlay_app(script: impl FnOnce(&mut OverlayApp) + 'static) {
    let _turn = wake_turn();
    let (_root, views) = folder(&[
        ("app.xaml", app("Hello")),
        ("card.xaml", plain()),
        ("restart.xaml", plain()),
    ]);
    let watched = views.clone();
    HotReload::start(namespaces(), Some(&views), move |_, reload| {
        if reload.file.ends_with("restart.xaml") {
            start(&watched);
        }
    });
    let mut tree = UiTree::new();
    let fixture = FixtureApp::create(&mut tree);
    let mut runner = artic_platform::Runner::new(
        tree,
        Blank,
        Box::new(artic_test::text::engine()),
        fixture.id(),
    );
    artic::xaml::testing::register(&mut runner);
    let visit = Rc::new(RefCell::new(None::<Visit>));
    let pending = Rc::clone(&visit);
    runner.hooks().after_drain(move |tree| {
        if let Some(check) = pending.take() {
            check(tree, fixture);
        }
    });
    let host = Scripted {
        script: move |app| script(&mut OverlayApp { app, visit, views }),
    };
    host.run(runner).unwrap();
}

/// Pairs each surface with its overlay text, in logical child order.
fn surface_alerts(tree: &UiTree, app: Handle<FixtureApp>) -> Vec<(NodeId, Option<String>)> {
    tree.children(TreeKind::Logical, app.id())
        .map(|id| (id, artic::xaml::testing::overlay_text(tree, id)))
        .collect()
}

// A bad save keeps the displayed view and all of its nodes. The next good save removes the alert.
#[test]
fn overlay_keeps_the_view_until_the_next_good_save() {
    run_overlay_app(|running| {
        let before = running.inspect(|tree, app| tree.subtree(app.id()));
        running.save("app.xaml", "<");
        running.inspect(move |tree, app| {
            assert!(before.iter().all(|id| tree.contains(*id)));
            assert_eq!(greeting(tree, app), "Hello");
            let alerts = surface_alerts(tree, app);
            assert_eq!(alerts.len(), 1);
            let text = alerts[0].1.as_deref().expect("the failure is visible");
            assert_eq!(text, failing().join("\n"));
            assert!(text.contains("app.xaml:") && text.contains("error:"));
        });
        running.save("app.xaml", &app("Fixed"));
        running.inspect(|tree, app| {
            assert_eq!(greeting(tree, app), "Fixed");
            assert!(surface_alerts(tree, app)[0].1.is_none());
        });
    });
}

// A replacement application surface shows the other file's failure until that file is fixed.
#[test]
fn overlay_tracks_multiple_files_across_an_application_swap() {
    run_overlay_app(|running| {
        running.save("card.xaml", "<");
        running.save("app.xaml", "<");
        let old = running.inspect(|tree, app| {
            let alerts = surface_alerts(tree, app);
            let text = alerts[0].1.as_ref().expect("two failed files");
            assert!(text.contains("app.xaml:") && text.contains("card.xaml:"));
            alerts[0].0
        });
        running.save("app.xaml", &app("New"));
        running.inspect(move |tree, app| {
            let alerts = surface_alerts(tree, app);
            assert_ne!(alerts[0].0, old);
            let text = alerts[0].1.as_ref().expect("card is still broken");
            assert!(text.contains("card.xaml:") && !text.contains("app.xaml:"));
        });
        running.save("card.xaml", &plain());
        running.inspect(|tree, app| assert!(surface_alerts(tree, app)[0].1.is_none()));
    });
}

// A new window gets the current alert, and a service restart in on_reload clears both windows.
#[test]
fn overlay_reaches_new_surfaces_and_clears_on_restart() {
    run_overlay_app(|running| {
        running.save("card.xaml", "<");
        running.inspect(|tree, app| {
            assert!(surface_alerts(tree, app)[0].1.is_some());
            let extra = artic::element::Surface::new().build(tree).id();
            artic::element::Children::add(tree, app.id(), extra);
        });
        running.inspect(|tree, app| {
            let alerts = surface_alerts(tree, app);
            assert_eq!(alerts.len(), 2);
            assert!(alerts[0].1.is_some());
            assert_eq!(alerts[0].1, alerts[1].1);
        });
        running.save("restart.xaml", &plain());
        running.inspect(|tree, app| {
            assert!(failing().is_empty());
            assert!(
                surface_alerts(tree, app)
                    .iter()
                    .all(|(_, text)| text.is_none())
            );
        });
    });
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

/// Starts hot reload on `views`, with an `on_reload` that starts hot reload on `views` again,
/// putting what the new service hears of in `restarted`.
fn start_restarting(views: &Path, restarted: Rc<RefCell<Option<Heard>>>) {
    let restart = views.to_path_buf();
    HotReload::start(namespaces(), Some(views), move |_, _| {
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

/// What a view of the fixture's code types at `root` shows: the login view's status line, or the
/// app's greeting.
fn shown(tree: &UiTree, root: NodeId) -> String {
    match (
        tree.handle::<LoginView>(root),
        tree.handle::<FixtureApp>(root),
    ) {
        (Some(login), _) => status(tree, login),
        (_, Some(app)) => greeting(tree, app),
        _ => panic!("a view of the fixture's code types"),
    }
}

/// What one reload reported, as the runner-driven tests note it: the file's name, and what each
/// view it swapped shows or the rendered problems.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    file: String,
    result: Result<Vec<String>, String>,
}

impl Seen {
    /// The reload `reload`, which arrived with `tree`.
    fn new(tree: &UiTree, reload: &Reload) -> Seen {
        let (file, _) = note(reload);
        let result = match &reload.result {
            Ok(swapped) => Ok(swapped.iter().map(|root| shown(tree, *root)).collect()),
            Err(diagnostics) => Err(diagnostics.render(&reload.sources)),
        };
        Seen { file, result }
    }
}

/// Runs an app that watches `views` and, once hot reload runs, creates a login view and the
/// fixture's app, which a reload swaps, with `on_reload` and `script` driving the loop, which wakes
/// the app only when the service's wake arrives.
fn run_watching(
    views: &Path,
    on_reload: impl FnMut(&mut UiTree, &Reload) + 'static,
    script: impl FnOnce(&mut WakeLoop<'_>, &RefCell<Vec<Seen>>) + 'static,
) {
    let _turn = wake_turn();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let reported = Rc::clone(&seen);
    let mut on_reload = on_reload;
    let watched = views.to_path_buf();
    let app = app_building(move |tree| {
        HotReload::start(namespaces(), Some(&watched), move |tree, reload| {
            on_reload(tree, &reload);
            reported.borrow_mut().push(Seen::new(tree, &reload));
        });
        let _ = LoginView::create(tree);
        let _ = FixtureApp::create(tree);
    });
    let host = WakeDriven::new(move |main| script(main, &seen));
    artic::run(host, Blank, app).expect("the run ends");
}

/// Writes the login view five times in a burst with `write` while the UI thread's loop runs, and
/// checks that each reload is of that view and the last one swapped in what was written last.
fn reloads_what_was_written_last(write: fn(&Path, &str)) {
    let (_root, views) = folder(&[("signin.xaml", login("8"))]);
    let file = views.join("signin.xaml");

    run_watching(
        &views,
        |_, _| {},
        move |main, seen| {
            let writer = std::thread::spawn(move || {
                for status in 1..=5 {
                    write_rapidly(&file, &login(&status.to_string()), 1, write);
                }
            });
            let last = Ok(vec!["5".to_owned()]);
            main.run_until(DEADLINE, || {
                seen.borrow().last().is_some_and(|seen| seen.result == last)
            });
            writer.join().expect("the writes");
            main.run_until(QUIET, || false);

            let seen = seen.borrow();
            assert!(
                seen.iter().all(|seen| seen.file == "signin.xaml"),
                "{seen:?}"
            );
            assert_eq!(
                seen.last().map(|seen| &seen.result),
                Some(&last),
                "{seen:?}"
            );
        },
    );
}

// Five saves in a burst, made while the UI thread's loop runs, load the view on the UI thread, the
// last time swapping in what was written last, however the watcher splits the writes into bursts.
#[test]
fn a_burst_of_writes_reloads_what_was_written_last() {
    reloads_what_was_written_last(save);
}

// Five writes in place in a burst, as some editors save, load the view, the last time swapping in
// what was written last, however the watcher splits each truncation and its write.
#[test]
fn a_burst_of_in_place_writes_reloads_what_was_written_last() {
    reloads_what_was_written_last(write_in_place);
}

// A folder of views moved into the folder, here with a view in a subfolder and a file that isn't a
// view, loads every view under it once, as nothing saves them, each swapping its code type's view.
#[test]
fn a_folder_moved_in_reloads_every_view_under_it() {
    let (root, views) = folder(&[]);
    let incoming = root.path().join("incoming");
    std::fs::create_dir_all(incoming.join("sub")).expect("the folder to move in");
    std::fs::write(incoming.join("a.xaml"), login("1")).expect("a view file");
    std::fs::write(incoming.join("notes.txt"), "").expect("a file");
    std::fs::write(incoming.join("sub/b.xaml"), app("2")).expect("a view file");
    let moved = views.join("incoming");

    run_watching(
        &views,
        |_, _| {},
        move |main, seen| {
            std::fs::rename(&incoming, &moved).expect("the folder moved in");
            main.run_until(DEADLINE, || seen.borrow().len() == 2);
            main.run_until(QUIET, || false);

            let mut seen: Vec<(String, Result<Vec<String>, String>)> = seen
                .borrow()
                .iter()
                .map(|seen| (seen.file.clone(), seen.result.clone()))
                .collect();
            seen.sort_by(|a, b| a.0.cmp(&b.0));
            assert_eq!(
                seen,
                [
                    ("a.xaml".to_owned(), Ok(vec!["1".to_owned()])),
                    ("b.xaml".to_owned(), Ok(vec!["2".to_owned()]))
                ]
            );
        },
    );
}

// A link in the folder to one of its subfolders isn't followed, as the view compiler doesn't follow
// one: removing the link leaves the subfolder watched, and a save in it reloads.
#[cfg(unix)]
#[test]
fn removing_a_link_to_a_subfolder_keeps_it_watched() {
    let (_root, views) = folder(&[]);
    let real = views.join("a");
    std::fs::create_dir(&real).expect("a subfolder");
    std::fs::write(real.join("signin.xaml"), login("8")).expect("a view file");
    let link = views.join("b");
    std::os::unix::fs::symlink(&real, &link).expect("a link to the subfolder");

    run_watching(
        &views,
        |_, _| {},
        move |main, seen| {
            std::fs::remove_file(&link).expect("the link");
            std::thread::sleep(QUIET);
            save(&real.join("signin.xaml"), &login("1"));
            main.run_until(DEADLINE, || !seen.borrow().is_empty());

            let seen = seen.borrow();
            assert_eq!(seen.len(), 1, "{seen:?}");
            assert_eq!(seen[0].file, "signin.xaml");
            assert_eq!(seen[0].result, Ok(vec!["1".to_owned()]));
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
            make_unseen_subfolder(&sub);
            report_rescan();
            reload_due(&mut UiTree::new());
            save(&sub.join("signin.xaml"), &login("1"));
            main.run_until(DEADLINE, || !seen.borrow().is_empty());

            let seen = seen.borrow();
            assert_eq!(seen.len(), 1, "{seen:?}");
            assert_eq!(seen[0].file, "signin.xaml");
            assert_eq!(seen[0].result, Ok(vec!["1".to_owned()]));
        },
    );
}

// An `on_reload` that restarts hot reload leaves the new service with its own callback, which gets
// the next reload: it swaps the view created after the restart, which the new service recorded.
#[test]
fn on_reload_may_restart_with_a_new_callback() {
    let (_root, views) = folder(&[("signin.xaml", login("8"))]);
    let file = views.join("signin.xaml");
    let restart = views.clone();
    let restarted = Rc::new(RefCell::new(Vec::new()));
    let into_restarted = Rc::clone(&restarted);
    let first = Cell::new(true);

    run_watching(
        &views,
        move |tree, _| {
            if first.replace(false) {
                let into = Rc::clone(&into_restarted);
                HotReload::start(namespaces(), Some(&restart), move |tree, reload| {
                    into.borrow_mut().push(Seen::new(tree, &reload));
                });
                let _ = LoginView::create(tree);
            }
        },
        move |main, seen| {
            write_rapidly(&file, &login("1"), 1, save);
            main.run_until(DEADLINE, || !seen.borrow().is_empty());
            write_rapidly(&file, &login("2"), 1, save);
            main.run_until(DEADLINE, || false);
            main.run_until(QUIET, || false);

            assert_eq!(seen.borrow().len(), 1);
        },
    );

    let restarted = restarted.borrow();
    assert_eq!(restarted.len(), 1, "{restarted:?}");
    assert_eq!(restarted[0].result, Ok(vec!["2".to_owned()]));
}

/// A host context with windows that records each window opened and closed, and whether the app
/// asked to exit.
#[derive(Debug, Default)]
struct Windowed {
    opened: Vec<SurfaceId>,
    closed: Vec<SurfaceId>,
    exited: bool,
}

impl HostContext for Windowed {
    fn request_frame(&mut self, _surface: SurfaceId) {}

    fn exit(&mut self) {
        self.exited = true;
    }

    fn clock(&self) -> Clock {
        Clock::frozen()
    }

    fn windows(&mut self) -> Option<&mut dyn Windows> {
        Some(self)
    }
}

impl Windows for Windowed {
    fn open(&mut self, _desc: &WindowDesc) -> SurfaceId {
        let id = SurfaceId::new(self.opened.len() as u64 + 1);
        self.opened.push(id);
        id
    }

    fn update(&mut self, _surface: SurfaceId, _desc: &WindowDesc) {}

    fn close(&mut self, surface: SurfaceId) {
        self.closed.push(surface);
    }
}

/// A host with windows that starts the app on a [`Windowed`] context, then hands `script` the app
/// and that context.
struct WithWindows<F> {
    script: F,
}

impl<F: FnOnce(&mut dyn AppHandler, &mut Windowed)> Host for WithWindows<F> {
    type Error = Infallible;

    fn targets(&self) -> TargetKind {
        TargetKind::Pixels
    }

    fn run(self, mut app: impl AppHandler + 'static) -> Result<(), Infallible> {
        let mut cx = Windowed::default();
        app.started(&mut cx, Waker::new(|| {}));
        (self.script)(&mut app, &mut cx);
        Ok(())
    }
}

/// Runs an app whose root is the fixture's app, built from `views`' `app.xaml` under hot reload, on
/// a host with windows; saves `saved` over `app.xaml`, reports it due and settles, then hands
/// `check` the surface nodes the app held before and after the reload and the host's record.
fn reload_the_running_app(
    saved: String,
    check: impl FnOnce(&[NodeId], &[NodeId], &Windowed) + 'static,
) {
    let _turn = wake_turn();
    let (_root, views) = folder(&[("app.xaml", app("Hello"))]);
    let before = Rc::new(RefCell::new(Vec::new()));
    let after = Rc::new(RefCell::new(Vec::new()));
    let (built, swapped) = (Rc::clone(&before), Rc::clone(&after));
    let watched = views.clone();
    let running = artic::App::new(move |tree| {
        HotReload::start(namespaces(), Some(&watched), move |tree, reload| {
            let roots = reload.result.as_ref().expect("the app's file loads");
            for root in roots {
                swapped
                    .borrow_mut()
                    .extend(tree.children(TreeKind::Logical, *root));
            }
        });
        let fixture = FixtureApp::create(tree);
        built
            .borrow_mut()
            .extend(tree.children(TreeKind::Logical, fixture.id()));
        fixture
    });
    let script = move |app: &mut dyn AppHandler, cx: &mut Windowed| {
        std::fs::write(views.join("app.xaml"), saved).expect("a view file");
        report_due(reported_path(&views, "app.xaml"));
        app.woken(cx);
        check(&before.borrow(), &after.borrow(), cx);
    };

    artic::run(WithWindows { script }, Blank, running).expect("the run ends");
}

// The application at the root of a running app swaps too: the runner closes the window of the
// surface the reload freed and opens one for the surface the file built.
#[test]
fn a_reload_of_the_running_application_opens_its_new_surface() {
    reload_the_running_app(app("Reloaded"), |before, after, host| {
        assert_eq!((before.len(), after.len()), (1, 1));
        assert_ne!(before, after);
        assert_eq!(host.opened, [SurfaceId::new(1), SurfaceId::new(2)]);
        assert_eq!(host.closed, [SurfaceId::new(1)]);
        assert!(!host.exited);
    });
}

// A reload of the running application that leaves no open surface ends the app, as at start.
#[test]
fn a_reload_that_closes_every_surface_ends_the_app() {
    let closed = app("Reloaded").replace(r#"Title="Fixture""#, r#"Title="Fixture" IsOpen="false""#);

    reload_the_running_app(closed, |_, after, host| {
        assert_eq!(after.len(), 1);
        assert_eq!(host.opened, [SurfaceId::new(1)]);
        assert_eq!(host.closed, [SurfaceId::new(1)]);
        assert!(host.exited);
    });
}
