// `compile_dir` as a build script calls it, with `OUT_DIR` set. Setting it is sound only while no
// other thread reads the environment, so this test runs without the harness, on the main thread
// alone.

mod common;

use artic_diagnostics::{Diagnostics, SourceId, SourceMap};
use artic_registry::{Registry, StaticInfo, register_static};
use artic_view::testing::{OPTIONS, element, static_item};
use artic_view::{Document, Language};
use artic_view_compiler::{CompileError, CratePaths, compile_dir};
use common::{Named, VIEW};
use std::any::TypeId;
use std::fs;

static PRIVATE: StaticInfo = StaticInfo::new("app::PRIVATE", "f32", TypeId::of::<f32>);
register_static!(PRIVATE);

/// Reads a view whose text is the path of a static item to assign to Width.
struct StaticView;

impl Language for StaticView {
    fn read(
        &self,
        sources: &SourceMap,
        file: SourceId,
        registry: &Registry,
    ) -> (Option<Document>, Diagnostics) {
        let path = sources.get(file).text();
        let info = registry.static_by_rust_path(path).expect("a linked item");
        let member = static_item(file, None, "Width", 1, info);
        let root = element(file, &OPTIONS, 0, vec![member]);
        (Some(Document { root }), Diagnostics::new())
    }

    fn crates(&self) -> Vec<&str> {
        Vec::new()
    }
}

// A directory with no views replaces `$OUT_DIR/views/` with nothing, and a directory whose path
// holds a newline is refused before anything is printed for Cargo. Windows can't name a directory
// so.
fn main() {
    let (_dir, root) = common::scratch("compile_dir");
    let out = root.join("out");
    fs::create_dir_all(out.join("views/stale")).expect("a writable temp dir");
    let views = root.join("views");
    fs::create_dir_all(&views).expect("a writable temp dir");
    // SAFETY: no other thread has started, so nothing reads the environment meanwhile.
    unsafe { std::env::set_var("OUT_DIR", &out) };

    compile_dir(&views, VIEW, &Named, &CratePaths::new()).expect("an empty directory compiles");
    assert!(!out.join("views").exists(), "the earlier output is removed");

    fs::write(views.join("hidden.view"), PRIVATE.rust_path).expect("a view file");
    compile_dir(&views, VIEW, &StaticView, &CratePaths::new()).expect("a hidden item compiles");

    if cfg!(not(windows)) {
        let bad = root.join("views\nx");
        fs::create_dir_all(&bad).expect("a writable temp dir");
        let error = compile_dir(&bad, VIEW, &Named, &CratePaths::new())
            .expect_err("a newline in the directory");
        assert!(
            matches!(error, CompileError::ControlCharacter { ref path } if path.ends_with("views\nx")),
            "{error}"
        );
    }
}
