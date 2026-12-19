/// The map used to compile and load the fixture app's views, including its control crates' URIs.
#[must_use]
pub fn namespaces() -> artic::xaml::NamespaceMap {
    let mut map = artic::xaml::namespaces();
    map.alias(
        "https://fixture.example/controls",
        &["artic_xaml_compiler_fixture_controls"],
    );
    map.alias(
        "https://fixture.example/docking",
        &["artic_xaml_compiler_fixture_docking"],
    );
    map
}
