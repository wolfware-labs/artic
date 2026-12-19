// `compile_dir`'s file work: every view under a directory compiled into a mirrored layout,
// sorted, with the errors of every view reported together.

mod common;

use artic_core::testing::{rerun, run_child};
use artic_view::testing::Silent;
use artic_view_compiler::{
    CompileError, CratePaths, Extension, compile_dir, compile_into, find_views,
};
use common::{Named, VIEW, registry};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const PANEL: &str = "Panel";

/// A fresh directory for one test, with `files` written under `views/`.
fn setup(test: impl AsRef<Path>, files: &[(&str, &str)]) -> (TempDir, PathBuf) {
    let (dir, root) = common::scratch(test);
    for (path, text) in files {
        let path = root.join("views").join(path);
        fs::create_dir_all(path.parent().expect("a parent")).expect("a writable temp dir");
        fs::write(path, text).expect("a writable temp dir");
    }
    (dir, root)
}

/// Runs `compile_into` from `dir` into `root/out`, for the files with `extension`.
fn run(root: &Path, dir: &Path, extension: Extension) -> Result<Vec<PathBuf>, CompileError> {
    compile_into(
        dir,
        &root.join("out"),
        extension,
        &Named,
        &registry(),
        &CratePaths::new(),
    )
}

// Two copies of one case get folders of their own. Setting up the second leaves the first's files.
#[test]
fn a_second_setup_of_a_case_leaves_the_first_alone() {
    let (_first_dir, first) = setup("twice", &[("a.view", PANEL)]);
    let (_second_dir, second) = setup("twice", &[]);
    assert_ne!(first, second);
    assert!(first.join("views/a.view").is_file());
}

// Dropping a case's guard removes its folder and the views written inside it.
#[test]
fn a_case_folder_goes_with_its_guard() {
    let (dir, root) = setup("dropped", &[("a.view", PANEL)]);
    drop(dir);
    assert!(!root.exists());
}

// The public walk returns matching files in order and checks its directory before reading it.
#[test]
fn view_walk_finds_nested_files() {
    let (_dir, root) = setup(
        "view_walk",
        &[("z.view", PANEL), ("a/b.view", PANEL), ("a/notes.txt", "")],
    );
    let dir = root.join("views");
    assert_eq!(
        find_views(&dir, VIEW).expect("read the views"),
        [dir.join("a/b.view"), dir.join("z.view")]
    );
    let invalid = root.join("bad\nfolder");
    assert!(matches!(
        find_views(&invalid, VIEW),
        Err(CompileError::ControlCharacter { path }) if path == invalid
    ));
}

// Views in subdirectories are written to the same layout under the output, other files are
// skipped, and the files read come back sorted.
#[test]
fn nested_views_mirror_the_layout() {
    let (_dir, root) = setup(
        "nested",
        &[("b.view", PANEL), ("a/c.view", PANEL), ("notes.txt", "x")],
    );
    let read = run(&root, &root.join("views"), VIEW).expect("valid views");
    assert_eq!(
        read,
        [root.join("views/a/c.view"), root.join("views/b.view")]
    );
    assert!(root.join("out/a/c.rs").is_file());
    assert!(root.join("out/b.rs").is_file());
    assert!(!root.join("out/notes.rs").exists());
}

// Every view is compiled: the errors of each failing view are reported together, at its path,
// and the views without errors are still written.
#[test]
fn every_failing_view_is_reported() {
    let (_dir, root) = setup(
        "failing",
        &[
            ("a.view", PANEL),
            ("b.view", "Gauge"),
            ("c.view", PANEL),
            ("d.view", "Knob"),
        ],
    );
    let error = run(&root, &root.join("views"), VIEW).expect_err("b and d have errors");
    let message = error.to_string();
    assert!(
        message.contains("b.view:1:1: error: no type `Gauge`"),
        "{message}"
    );
    assert!(
        message.contains("d.view:1:1: error: no type `Knob`"),
        "{message}"
    );
    assert!(message.find("b.view") < message.find("d.view"), "{message}");
    assert_eq!(error.summary(), "2 errors in 2 views");
    assert!(root.join("out/a.rs").is_file());
    assert!(root.join("out/c.rs").is_file());
}

// The summary counts in the singular too, and is the message itself for an error that isn't a
// view's.
#[test]
fn summary_counts_errors_and_views() {
    let (_dir, root) = setup("summary", &[("a.view", "Gauge")]);
    let error = run(&root, &root.join("views"), VIEW).expect_err("a has an error");
    assert_eq!(error.summary(), "1 error in 1 view");
    let missing = run(&root, &root.join("absent"), VIEW).expect_err("no directory");
    assert_eq!(missing.summary(), missing.to_string());
}

// A directory that doesn't exist is an I/O error naming it, and Debug, which build scripts print,
// adds the cause.
#[test]
fn missing_dir_is_an_io_error() {
    let (_dir, root) = setup("missing", &[]);
    let error = run(&root, &root.join("views"), VIEW).expect_err("no directory");
    assert!(
        matches!(error, CompileError::Io { ref path, .. } if path.ends_with("views")),
        "{error}"
    );
    assert!(
        error
            .to_string()
            .ends_with("views couldn't be read or written"),
        "{error}"
    );
    let cause = std::error::Error::source(&error).expect("the io error");
    assert_eq!(format!("{error:?}"), format!("{error}: {cause}"));
}

// A view whose name holds a control character is refused before the output is removed or written,
// since the name would start a line of its own in Cargo's `rerun-if-changed` output. Windows can't
// name a file so.
#[cfg(not(windows))]
#[test]
fn control_character_in_a_name_is_refused() {
    let name = "a\nfn x() {}\n.view";
    let (_dir, root) = setup("control_character", &[("b.view", PANEL)]);
    run(&root, &root.join("views"), VIEW).expect("a valid view");
    fs::write(root.join("views").join(name), PANEL).expect("writable");
    let error = run(&root, &root.join("views"), VIEW).expect_err("a newline in a name");
    assert!(
        matches!(error, CompileError::ControlCharacter { ref path } if path.ends_with(name)),
        "{error}"
    );
    assert!(
        error.to_string().contains(r"a\nfn x() {}\n.view"),
        "{error}"
    );
    assert!(
        root.join("out/b.rs").is_file(),
        "the earlier output is kept"
    );
}

// A control character in a folder under the directory, or in the directory itself, is refused
// the same way.
#[cfg(not(windows))]
#[test]
fn control_character_in_a_folder_is_refused() {
    let (_dir, root) = setup("control_folder", &[("a\nb/c.view", PANEL)]);
    let error = run(&root, &root.join("views"), VIEW).expect_err("a newline in a folder");
    assert!(
        matches!(error, CompileError::ControlCharacter { ref path } if path.ends_with("a\nb/c.view")),
        "{error}"
    );
    let dir = root.join("views\nx");
    fs::create_dir_all(&dir).expect("a writable temp dir");
    fs::write(dir.join("c.view"), PANEL).expect("a writable temp dir");
    let error = run(&root, &dir, VIEW).expect_err("a newline in the directory");
    assert!(
        matches!(error, CompileError::ControlCharacter { ref path } if *path == dir),
        "{error}"
    );
}

// An absolute directory names each view relative to it, so the header has no absolute path.
#[test]
fn absolute_dir_is_shown_relative() {
    let (_dir, root) = setup("absolute", &[("a.view", PANEL)]);
    run(&root, &root.join("views"), VIEW).expect("a valid view");
    let rust = fs::read_to_string(root.join("out/a.rs")).expect("written");
    assert!(rust.starts_with("// Generated from a.view.\n"), "{rust}");
}

// A directory reached through `..` names each view relative to it, so its output stays in the
// output directory.
#[test]
fn parent_relative_dir_stays_in_the_output() {
    let (_dir, root) = setup("parent_relative", &[("a.view", PANEL)]);
    let cwd = std::env::current_dir().expect("a current directory");
    let views = root.join("views");
    let shared = cwd
        .ancestors()
        .find(|ancestor| views.starts_with(ancestor))
        .expect("an ancestor both share");
    let dir = cwd
        .strip_prefix(shared)
        .expect("below it")
        .components()
        .map(|_| Path::new(".."))
        .collect::<PathBuf>()
        .join(views.strip_prefix(shared).expect("below it"));
    assert!(dir.starts_with(".."), "{}", dir.display());

    run(&root, &dir, VIEW).expect("a valid view");

    assert!(root.join("out/a.rs").is_file());
}

// A view that's gone leaves no output behind, so an `include!` of it fails instead of building
// the old view.
#[test]
fn removed_view_leaves_no_output() {
    let (_dir, root) = setup("removed", &[("a.view", PANEL)]);
    run(&root, &root.join("views"), VIEW).expect("a valid view");
    fs::remove_file(root.join("views/a.view")).expect("removable");
    fs::write(root.join("views/b.view"), PANEL).expect("writable");
    run(&root, &root.join("views"), VIEW).expect("a valid view");
    assert!(!root.join("out/a.rs").exists());
    assert!(root.join("out/b.rs").is_file());
}

// `Debug` shows the rendered diagnostics, so a build script that unwraps the error prints them
// rather than the source map.
#[test]
fn debug_renders_the_diagnostics() {
    let (_dir, root) = setup("debug", &[("a.view", "Gauge")]);
    let error = run(&root, &root.join("views"), VIEW).expect_err("a has errors");
    let shown = format!("{error:?}");
    assert!(
        shown.contains("no type `Gauge`") && !shown.contains("SourceMap"),
        "{shown}"
    );
}

// A symlink to a directory isn't followed, so a link back to an ancestor ends instead of
// recursing until the stack overflows.
#[cfg(unix)]
#[test]
fn directory_symlink_is_not_followed() {
    let (_dir, root) = setup("symlink", &[("a.view", PANEL)]);
    std::os::unix::fs::symlink(root.join("views"), root.join("views/loop")).expect("a symlink");
    let read = run(&root, &root.join("views"), VIEW).expect("a valid view");
    assert_eq!(read, [root.join("views/a.view")]);
}

// Outside a build script there is no `OUT_DIR` to write to, and `compile_dir` says so.
#[test]
fn compile_dir_needs_out_dir() {
    assert!(
        std::env::var_os("OUT_DIR").is_none(),
        "Cargo sets OUT_DIR only for build scripts"
    );

    let result = compile_dir("views", VIEW, &Named, &CratePaths::new());

    assert!(matches!(result, Err(CompileError::NoOutDir)), "{result:?}");
}

/// Set in the child a `compile_dir` test runs through `run_as_build_script`, which then compiles.
const VIEWS_DIR_CHILD: &str = "ARTIC_VIEWS_DIR_CHILD";

/// Runs `test` again as a child, as Cargo runs a build script: in the crate folder `root`, with a
/// `views/` in it and `OUT_DIR` set. Returns the child's stdout, after checking it ran the test and
/// passed.
fn run_as_build_script(test: &str, root: &Path) -> String {
    fs::create_dir_all(root.join("views")).expect("a writable temp dir");
    run_child(
        rerun(test, VIEWS_DIR_CHILD)
            .current_dir(root)
            .env("CARGO_MANIFEST_DIR", root)
            .env("OUT_DIR", root.join("out")),
    )
}

// `compile_dir` sets `ARTIC_VIEWS_DIR` for the crate it builds to the views folder's absolute path,
// though the build script names it relative to the crate. The test runs itself again as a child,
// in a crate folder of its own with `OUT_DIR` set, and reads what the child prints for Cargo.
#[test]
fn compile_dir_tells_cargo_the_views_folder() {
    if std::env::var_os(VIEWS_DIR_CHILD).is_some() {
        compile_dir("views", VIEW, &Named, &CratePaths::new())
            .expect("an empty directory compiles");
        return;
    }
    let (_dir, root) = setup("views_dir", &[]);
    let stdout = run_as_build_script("compile_dir_tells_cargo_the_views_folder", &root);
    let expected = format!(
        "cargo:rustc-env=ARTIC_VIEWS_DIR={}",
        root.join("views").display()
    );
    assert!(
        stdout.lines().any(|line| line.ends_with(&expected)),
        "{stdout}"
    );
}

// A views folder whose path isn't UTF-8 can't reach the app through `option_env!`, which yields a
// `&str`: `compile_dir` doesn't set `ARTIC_VIEWS_DIR` and warns, naming the folder, and the build
// script still succeeds. The test runs itself again as a child in a crate folder so named; macOS
// refuses such a folder name.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn compile_dir_warns_for_a_views_folder_that_is_not_utf8() {
    use std::os::unix::ffi::OsStrExt;
    if std::env::var_os(VIEWS_DIR_CHILD).is_some() {
        compile_dir("views", VIEW, &Named, &CratePaths::new())
            .expect("an empty directory compiles");
        return;
    }
    let (_dir, root) = setup(std::ffi::OsStr::from_bytes(b"views_dir_\xff"), &[]);
    let stdout = run_as_build_script(
        "compile_dir_warns_for_a_views_folder_that_is_not_utf8",
        &root,
    );
    let folder = root.join("views").display().to_string();
    assert!(!stdout.contains("cargo:rustc-env="), "{stdout}");
    assert!(
        stdout.lines().any(|line| line.contains("cargo:warning=")
            && line.contains("UTF-8")
            && line.ends_with(&folder)),
        "{stdout}"
    );
}

/// Checks that `compile_dir(dir)`, run by `test` as a build script in the crate folder
/// `crate_folder`, is refused at the views folder's absolute path, before it touches its output or
/// prints anything. The child that `test` runs calls `compile_dir` and checks the error.
#[cfg(not(windows))]
fn assert_compile_dir_refuses(test: &str, crate_folder: &str, dir: &str) {
    if std::env::var_os(VIEWS_DIR_CHILD).is_some() {
        let manifest =
            PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("set by the parent"));
        let result = compile_dir(dir, VIEW, &Named, &CratePaths::new());
        assert!(
            matches!(result, Err(CompileError::ControlCharacter { ref path }) if *path == manifest.join(dir)),
            "{result:?}"
        );
        return;
    }
    let (_dir, root) = setup(crate_folder, &[]);
    fs::create_dir_all(root.join("out/views/stale")).expect("a writable temp dir");
    let stdout = run_as_build_script(test, &root);
    assert!(!stdout.contains("cargo:"), "{stdout}");
    assert!(
        root.join("out/views/stale").is_dir(),
        "the earlier output is left as it is"
    );
}

// A crate folder whose path holds a control character is refused before `compile_dir` touches its
// output or prints anything, since the views folder's absolute path goes into Cargo's output too.
// The test runs itself again as a child in such a folder, which checks the error. Windows can't
// name a folder so.
#[cfg(not(windows))]
#[test]
fn compile_dir_refuses_a_control_character_in_the_crate_folder() {
    assert_compile_dir_refuses(
        "compile_dir_refuses_a_control_character_in_the_crate_folder",
        "crate_folder\nx",
        "views",
    );
}

// A control character in the folder the build script names is refused the same way, and the error
// names that folder's absolute path, as for one in the crate folder.
#[cfg(not(windows))]
#[test]
fn compile_dir_refuses_a_control_character_in_the_views_folder() {
    assert_compile_dir_refuses(
        "compile_dir_refuses_a_control_character_in_the_views_folder",
        "views_folder",
        "vi\nws",
    );
}

/// Set in the child that `exit_reports_and_fails_the_build_script` runs, which then calls `exit`.
const EXIT_CHILD: &str = "ARTIC_EXIT_CHILD";

// `exit` ends the process with code 1, the rendered problems on stderr and Cargo's one-line summary
// on stdout. The test runs itself again as a child, which exits; the harness prints the test's name
// on the line the child's first output continues, so the summary ends a line rather than starts
// one.
#[test]
fn exit_reports_and_fails_the_build_script() {
    if std::env::var_os(EXIT_CHILD).is_some() {
        let root = std::env::current_dir().expect("the test folder");
        run(&root, &root.join("views"), VIEW)
            .expect_err("a has an error")
            .exit();
    }
    let (_dir, root) = setup("exit", &[("a.view", "Gauge")]);
    let output = rerun("exit_reports_and_fails_the_build_script", EXIT_CHILD)
        .current_dir(&root)
        .output()
        .expect("the test binary runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stdout}\n{stderr}");
    assert!(
        stderr.contains("a.view:1:1: error: no type `Gauge`"),
        "{stderr}"
    );
    assert!(
        stdout
            .lines()
            .any(|line| line.ends_with("cargo::error=1 error in 1 view")),
        "{stdout}"
    );
}

// A view its language fails to read without reporting why still fails the build, at the view,
// rather than passing and leaving its output missing.
#[test]
fn a_view_read_with_no_error_still_fails() {
    let (_dir, root) = setup("silent", &[("a.view", PANEL)]);
    let error = compile_into(
        &root.join("views"),
        &root.join("out"),
        VIEW,
        &Silent,
        &registry(),
        &CratePaths::new(),
    )
    .expect_err("a view wasn't compiled");
    let message = error.to_string();
    assert!(
        message.contains(
            "a.view:1:1: error: this view wasn't compiled, and its language reported no error"
        ),
        "{message}"
    );
    assert_eq!(error.summary(), "1 error in 1 view");
}

// Only the files with the given extension are compiled: another extension picks other files, and
// a name that merely contains the extension is left alone.
#[test]
fn only_files_with_the_extension_are_compiled() {
    let (_dir, root) = setup(
        "extension",
        &[("a.view", PANEL), ("b.card", PANEL), ("c.card.bak", PANEL)],
    );
    let read = run(&root, &root.join("views"), Extension::new("card")).expect("valid views");
    assert_eq!(read, [root.join("views/b.card")]);
    assert!(root.join("out/b.rs").is_file());
    assert!(!root.join("out/a.rs").exists());
    assert!(!root.join("out/c.rs").exists());
    let read = run(&root, &root.join("views"), VIEW).expect("valid views");
    assert_eq!(read, [root.join("views/a.view")]);
}
