//! Tests that build another cargo project against this checkout: where the repository is, the
//! workspace's lock file for the project, and a `cargo` run that the outer test's own package and
//! coverage variables do not reach.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// The variables cargo sets for the package whose tests run, or that a coverage run sets for its
/// own profiles and rustc wrapper, by name or prefix. The project is another package, so it gets
/// none of them; the user's configuration, such as `CARGO_NET_OFFLINE` or a linker, stays.
const OUTER_PACKAGE: [&str; 12] = [
    "CARGO_MANIFEST_",
    "CARGO_PKG_",
    "CARGO_CRATE_NAME",
    "CARGO_BIN_",
    "CARGO_PRIMARY_PACKAGE",
    "CARGO_TARGET_TMPDIR",
    "CARGO_TARGET_DIR",
    "CARGO_RUSTC_CURRENT_DIR",
    "CARGO_LLVM_COV",
    "OUT_DIR",
    "LLVM_PROFILE_FILE",
    "__CARGO_LLVM_COV",
];

/// Set when a coverage run made itself `RUSTC_WRAPPER`, to instrument the workspace's crates.
const COVERAGE_WRAPPER: &str = "__CARGO_LLVM_COV_RUSTC_WRAPPER";

/// The `RUSTC_WRAPPER` the user had before the coverage run replaced it, such as `sccache`.
const USER_WRAPPER: &str = "__CARGO_LLVM_COV_RUSTC_WRAPPER_PRE_EXISTING";

/// The repository root.
pub fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the crate is two levels below the repository")
}

/// `path` as TOML and messages write it, with `/` separators.
pub fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Copies the workspace's lock file into `dir`, so a project built there resolves the third-party
/// crates to the versions the workspace already built.
pub fn seed_lock(dir: &Path) {
    fs::copy(repository().join("Cargo.lock"), dir.join("Cargo.lock"))
        .expect("the workspace's lock file");
}

/// Runs `cargo` with `args` in `dir`, building into `target`, without the outer package's
/// variables and with the user's own rustc wrapper in place of a coverage run's.
pub fn cargo_outside(dir: &Path, target: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO"));
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy();
        if OUTER_PACKAGE.iter().any(|prefix| name.starts_with(prefix)) {
            command.env_remove(name.as_ref());
        }
    }
    if std::env::var_os(COVERAGE_WRAPPER).is_some() {
        match std::env::var_os(USER_WRAPPER) {
            Some(wrapper) => command.env("RUSTC_WRAPPER", wrapper),
            None => command.env_remove("RUSTC_WRAPPER"),
        };
    }
    command
        .args(args)
        .current_dir(dir)
        .env("CARGO_TARGET_DIR", target)
        .output()
        .expect("cargo runs")
}
