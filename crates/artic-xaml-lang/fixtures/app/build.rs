//! Compiles the views under `src/views` with artic's map and the fixture control crates' URIs.

use artic_xaml_compiler_fixture_controls as _;
use artic_xaml_compiler_fixture_docking as _;

include!("src/namespaces.rs");

fn main() {
    artic::xaml::compile_dir("src/views", &namespaces()).unwrap_or_else(|error| error.exit());
}
