//! An app outside the workspace, built with `cargo` from a test, for what only a real build shows:
//! a build script compiling views, rustc errors in the views it writes.

use artic_test::workspace::{apps_target, cargo_outside, repository, seed_lock, slashes};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use tempfile::TempDir;

/// The target directory every app shares, so artic is built once for all of them.
fn target() -> PathBuf {
    apps_target(Path::new(env!("CARGO_TARGET_TMPDIR")))
}

/// An app that depends on artic, whose build script compiles its views with
/// `artic::xaml::compile_dir` and ends with `CompileError::exit` when they have errors.
pub struct App {
    /// Its directory.
    pub dir: PathBuf,
    /// Keeps this app's files alive until the test drops it.
    _folder: TempDir,
}

impl App {
    /// Writes the app `name`'s manifest, with `targets` (such as `[[bin]]` tables) in it, its build
    /// script compiling the views under `views`, and the workspace's lock file, in a fresh
    /// folder under the test's temporary directory.
    pub fn new(name: &str, targets: &str, views: &str) -> App {
        let folder = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("a temporary folder");
        let dir = folder.path().join(name);
        let views_dir = dir.join(views);
        fs::create_dir_all(&views_dir).expect("the app's directory");
        let artic = slashes(&repository().join("crates/artic"));
        let manifest = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
       [workspace]\n\n{targets}[dependencies]\nartic = {{ path = '{artic}' }}\n\n\
       [build-dependencies]\nartic = {{ path = '{artic}', features = [\"xaml-compiler\"] }}\n"
        );
        let build_script = format!(
            "fn main() {{\n  artic::xaml::compile_dir(\"{views}\", &artic::xaml::namespaces())\n    \
       .unwrap_or_else(|error| error.exit());\n}}\n"
        );
        fs::write(dir.join("Cargo.toml"), manifest).expect("the manifest");
        fs::write(dir.join("build.rs"), build_script).expect("the build script");
        seed_lock(&dir);
        App {
            dir,
            _folder: folder,
        }
    }

    /// Runs `cargo` with `args` in the app, without the outer package's variables and with the
    /// user's own rustc wrapper in place of a coverage run's, in the `target` directory every app
    /// shares.
    pub fn cargo(&self, args: &[&str]) -> Output {
        cargo_outside(&self.dir, &target(), args)
    }

    /// `output`'s stderr with `/` separators, the app's directory written `$DIR` and the shared
    /// target directory `$TARGET`.
    pub fn stderr(&self, output: &Output) -> String {
        String::from_utf8_lossy(&output.stderr)
            .replace('\\', "/")
            .replace(&slashes(&self.dir), "$DIR")
            .replace(&slashes(&target()), "$TARGET")
    }
}
