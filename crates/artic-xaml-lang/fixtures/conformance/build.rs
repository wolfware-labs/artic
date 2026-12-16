//! Compiles each parser or compiler fixture separately so diagnostics become comparison data.

use artic::view::{SourceMap, crate_paths};
use artic::xaml::Xaml;
use artic_diagnostics::CappedDiagnostics;
use artic_registry::{Registry, StaticReach};
use artic_view::{CheckedView, Language};
use artic_view_compiler::{CompileError, Extension, compile_str, find_views};
use artic_xaml_compiler_fixture_app::namespaces;
use artic_xaml_compiler_fixture_controls as _;
use artic_xaml_compiler_fixture_docking as _;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

/// The extension shared by every fixture directory walk.
const XAML: Extension = Extension::new(Xaml::EXTENSION);

/// Generates the fixture table or reports the compilation error.
fn main() {
    generate().unwrap_or_else(|error| error.exit());
}

/// Attaches the path to an I/O error.
fn at<T>(path: &Path, result: io::Result<T>) -> Result<T, CompileError> {
    result.map_err(|error| CompileError::Io {
        path: path.to_owned(),
        error,
    })
}

/// Writes a compiled view and the adapter that exposes its named handles to the comparison.
fn compiled_view(
    modules: &mut String,
    cases: &Path,
    index: usize,
    rust: String,
    view: CheckedView,
) -> Result<String, CompileError> {
    if view.code_type.is_some() {
        return Ok(String::from("Compiled::CodeType"));
    }
    let target = cases.join(format!("{index}.rs"));
    at(&target, fs::write(&target, rust))?;
    let _ = writeln!(modules, "mod case_{index} {{ include!({target:?});");
    modules.push_str("/// Builds the compiled fixture and collects its named handles.\n");
    modules.push_str("pub fn built(tree: &mut UiTree) -> super::Built {\n");
    modules.push_str("let view = build(tree);\n");
    modules.push_str("super::Built { root: view.root.id(), names: vec![\n");
    for name in view.names {
        let _ = writeln!(modules, "({:?}, view.{}.id()),", name.name.text, name.field);
    }
    modules.push_str("] } } }\n");
    Ok(format!("Compiled::Built(case_{index}::built)"))
}

/// Lists the XAML files in a fixture folder and tracks the directory for Cargo.
fn views(dir: &Path) -> Result<Vec<PathBuf>, CompileError> {
    println!("cargo:rerun-if-changed={}", dir.display());
    find_views(dir, XAML)
}

/// Names a fixture under the crates folder with the same separators on every platform.
fn name(crates: &Path, path: &Path) -> String {
    path.strip_prefix(crates)
        .expect("a fixture under crates")
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Writes the generated comparison cases and fixture app view names.
fn generate() -> Result<(), CompileError> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("a fixture under crates/artic-xaml-lang/fixtures");
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or(CompileError::NoOutDir)?);
    let cases = out.join("cases");
    at(&cases, fs::create_dir_all(&cases))?;
    let registry = Registry::from_link_time()?.with_static_reach(StaticReach::Every);
    let xaml = Xaml::new(namespaces());
    let paths = crate_paths();
    let mut modules = String::new();
    let mut rows = Vec::new();
    for folder in [
        "artic-xaml/tests/fixtures",
        "artic-xaml-lang/tests/fixtures",
    ] {
        for path in views(&crates.join(folder))? {
            let name = name(crates, &path);
            let mut sources = SourceMap::new();
            let file = sources.add(&name, at(&path, fs::read_to_string(&path))?);
            let i = rows.len();
            let compiled = match compile_str(&sources, file, &xaml, &registry, &paths) {
                Ok(rust) => {
                    let (document, _) = xaml.read(&sources, file, &registry);
                    let view = artic_view::check(
                        &document.expect("a compiled document"),
                        &mut CappedDiagnostics::new(usize::MAX),
                    );
                    compiled_view(&mut modules, &cases, i, rust, view)?
                }
                Err(errors) => {
                    let target = cases.join(format!("{i}.txt"));
                    at(&target, fs::write(&target, errors.render(&sources)))?;
                    format!("Compiled::Refused(include_str!({target:?}))")
                }
            };
            rows.push(format!(
                "Case {{ path: {name:?}, source: include_str!({path:?}), \
                 compiled: {compiled}, load: Loader::load }}"
            ));
        }
    }
    modules.push_str("/// The corpus and compiler fixtures, in walk order.\n");
    let _ = writeln!(
        modules,
        "pub static CASES: &[Case] = &[{}];",
        rows.join(",\n")
    );
    modules.push_str("/// The fixture app's XAML views, in walk order.\n");
    modules.push_str("pub static APP_VIEWS: &[&str] = &[\n");
    for path in views(&crates.join("artic-xaml-lang/fixtures/app/src/views"))? {
        let _ = writeln!(modules, "{:?},", name(crates, &path));
    }
    modules.push_str("];\n");
    let table = out.join("cases.rs");
    at(&table, fs::write(&table, modules))
}
