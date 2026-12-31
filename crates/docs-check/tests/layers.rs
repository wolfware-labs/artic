//! Checks the crate graph against `docs/architecture.md`: every edge Cargo has is in its tables and
//! every edge there is in Cargo, each crate's layer is its depth, dev-dependencies break the layers
//! only where the exceptions table says so, only launchers in the layers reach adapters, no
//! layered crate reaches a launcher, and the facade adds no seam's crate by default.

use artic_test::workspace::repository;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

const ARCHITECTURE: &str = "docs/architecture.md";
const SEAMS: &str = "| Seam | Interface | v1 |";
const LAYERS: &str = "| Layer | Crates | Role |";
const LAUNCHERS: &str = "| Launcher | Target |";
const DEPENDENCIES: &str = "| Crate | Depends on | Dev-dependencies |";
const EXCEPTIONS: &str = "| Crate | Dev-depends on | Why |";
const README_LAYERS: &str = "| Layer | Crate | Responsibility |";

fn read(path: &str) -> String {
    std::fs::read_to_string(repository().join(path))
        .unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// One edge as a table cell writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Edge {
    name: String,
    planned: bool,
    features: Vec<String>,
}

/// The rows of the table in `document` (read from `path`) whose header line is `header`, each a
/// list of trimmed cells.
fn table(document: &str, path: &str, header: &str) -> Vec<Vec<String>> {
    let mut lines = document
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != header)
        .skip(1);
    let width = cells(header).len();
    if let Some(separator) = lines.next() {
        let dashes = cells(separator);
        assert!(
            dashes.len() == width
                && dashes
                    .iter()
                    .all(|cell| !cell.is_empty() && cell.chars().all(|c| matches!(c, '-' | ':'))),
            "{path}: the table headed {header} has `{separator}` where its separator should be"
        );
    }
    let mut rows = Vec::new();
    for line in lines.by_ref() {
        if !line.starts_with('|') {
            break;
        }
        let row = cells(line);
        assert!(
            row.len() == width,
            "{path}: `{line}` has {} cells; the table headed {header} has {width}",
            row.len()
        );
        rows.push(row);
    }
    assert!(
        !rows.is_empty(),
        "{path} has no table headed {header}, or it has no rows"
    );
    let next = lines.find(|line| !line.is_empty());
    assert!(
        !next.is_some_and(|line| line.starts_with('|')),
        "blank line inside the table headed {header} in {path}"
    );
    rows
}

fn cells(line: &str) -> Vec<String> {
    line.trim_matches('|')
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
}

/// Every backticked name in `text`.
fn names(text: &str) -> Vec<String> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// The edges a dependency cell lists: `none`, or backticked crates separated by commas, each
/// optionally followed by `(planned)`, `(planned #N)`, one or more `feature `f``, or both,
/// separated by `, `.
fn cell(text: &str) -> Result<Vec<Edge>, String> {
    if text == "none" {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for (index, character) in text.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                items.push(&text[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    items.push(&text[start..]);
    items.into_iter().map(|item| edge(item.trim())).collect()
}

fn edge(item: &str) -> Result<Edge, String> {
    let bad = || {
        format!("`{item}` isn't a crate in backticks with an optional (planned #N, feature `f`)")
    };
    let rest = item.strip_prefix('`').ok_or_else(bad)?;
    let (name, rest) = rest.split_once('`').ok_or_else(bad)?;
    let rest = rest.trim();
    let mut edge = Edge {
        name: name.to_owned(),
        planned: false,
        features: Vec::new(),
    };
    if rest.is_empty() {
        return Ok(edge);
    }
    let qualifiers = rest
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .ok_or_else(bad)?;
    for qualifier in qualifiers.split(", ") {
        if qualifier == "planned" {
            edge.planned = true;
        } else if let Some(issue) = qualifier.strip_prefix("planned #") {
            if issue.is_empty() || !issue.chars().all(|digit| digit.is_ascii_digit()) {
                return Err(bad());
            }
            edge.planned = true;
        } else if let Some(feature) = qualifier
            .strip_prefix("feature `")
            .and_then(|rest| rest.strip_suffix('`'))
        {
            edge.features.push(feature.to_owned());
        } else {
            return Err(bad());
        }
    }
    Ok(edge)
}

/// A workspace package as `cargo metadata` describes it.
#[derive(Debug, PartialEq)]
struct Package {
    /// Whether its `publish` lets it be published: unset, or a non-empty list of registries.
    publish: bool,
    /// Workspace dependencies by kind (`normal` takes build dependencies too), each with whether
    /// it's optional.
    dependencies: BTreeMap<&'static str, BTreeMap<String, bool>>,
    features: BTreeMap<String, Vec<String>>,
}

fn metadata() -> BTreeMap<String, Package> {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(repository())
        .output()
        .expect("cargo metadata runs");
    assert!(output.status.success(), "cargo metadata failed");
    packages(&serde_json::from_slice(&output.stdout).expect("cargo metadata prints JSON"))
}

/// The workspace packages in `cargo metadata`'s output.
fn packages(json: &Value) -> BTreeMap<String, Package> {
    let packages = json["packages"].as_array().expect("packages");
    let members: BTreeSet<&str> = packages
        .iter()
        .filter_map(|package| package["name"].as_str())
        .collect();
    packages
        .iter()
        .map(|package| {
            let name = package["name"].as_str().expect("a name").to_owned();
            let mut dependencies: BTreeMap<&'static str, BTreeMap<String, bool>> = BTreeMap::new();
            for dependency in package["dependencies"].as_array().expect("dependencies") {
                let target = dependency["name"].as_str().expect("a dependency name");
                if !members.contains(target) || target == name {
                    continue;
                }
                let kind = if dependency["kind"].as_str() == Some("dev") {
                    "dev"
                } else {
                    "normal"
                };
                let optional = dependency["optional"].as_bool().unwrap_or(false);
                dependencies
                    .entry(kind)
                    .or_default()
                    .insert(target.to_owned(), optional);
            }
            let features = package["features"]
                .as_object()
                .expect("features")
                .iter()
                .map(|(feature, enables)| {
                    let enables = enables.as_array().expect("a feature list");
                    (
                        feature.clone(),
                        enables
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect(),
                    )
                })
                .collect();
            let publish = package["publish"]
                .as_array()
                .is_none_or(|registries| !registries.is_empty());
            (
                name,
                Package {
                    publish,
                    dependencies,
                    features,
                },
            )
        })
        .collect()
}

/// The architecture's tables, read once.
struct Architecture {
    seams: BTreeMap<String, Vec<String>>,
    layers: BTreeMap<String, Option<usize>>,
    launchers: BTreeSet<String>,
    depends: BTreeMap<String, Vec<Edge>>,
    dev: BTreeMap<String, Vec<Edge>>,
    exceptions: Vec<(String, Vec<String>)>,
}

impl Architecture {
    /// Reads the tables of `document`, written as docs/architecture.md writes them.
    fn parse(document: &str) -> Architecture {
        let mut seams = BTreeMap::new();
        for row in table(document, ARCHITECTURE, SEAMS) {
            assert!(
                seams.insert(row[0].clone(), names(&row[2])).is_none(),
                "the Seams table has two {} rows",
                row[0]
            );
        }
        let mut layers = BTreeMap::new();
        for row in table(document, ARCHITECTURE, LAYERS) {
            let layer =
                if row[0] == "outside" {
                    None
                } else {
                    Some(row[0].parse().unwrap_or_else(|_| {
                        panic!("layer `{}` isn't a number or `outside`", row[0])
                    }))
                };
            for name in names(&row[1]) {
                assert!(
                    layers.insert(name.clone(), layer).is_none(),
                    "{name} is in two Layers rows"
                );
            }
        }
        let launchers = table(document, ARCHITECTURE, LAUNCHERS)
            .into_iter()
            .flat_map(|row| names(&row[0]))
            .collect();
        let mut depends = BTreeMap::new();
        let mut dev = BTreeMap::new();
        let mut rows = BTreeSet::new();
        let mut problems = Vec::new();
        for row in table(document, ARCHITECTURE, DEPENDENCIES) {
            let crate_name = names(&row[0]).concat();
            if !rows.insert(crate_name.clone()) {
                problems.push(format!("{crate_name} has two dependency rows"));
            }
            for (column, edges) in [(&row[1], &mut depends), (&row[2], &mut dev)] {
                match cell(column) {
                    Ok(list) => {
                        edges.insert(crate_name.clone(), list);
                    }
                    Err(problem) => problems.push(format!("{crate_name}: {problem}")),
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        let exceptions = table(document, ARCHITECTURE, EXCEPTIONS)
            .into_iter()
            .map(|row| {
                let crate_name = if row[0] == "any crate" {
                    row[0].clone()
                } else {
                    names(&row[0]).concat()
                };
                (crate_name, names(&row[1]))
            })
            .collect();
        Architecture {
            seams,
            layers,
            launchers,
            depends,
            dev,
            exceptions,
        }
    }

    /// Checks the tables' shape against the workspace: the three Seams rows each name a crate, and
    /// every crate a table names is a workspace member in a layer.
    fn validate(&self, packages: &BTreeMap<String, Package>) -> Vec<String> {
        let mut problems = Vec::new();
        let rows: Vec<&str> = self.seams.keys().map(String::as_str).collect();
        if rows != ["Host", "Renderer", "UI language"] {
            problems.push(format!(
                "the Seams table has rows {rows:?}, not Host, Renderer and UI language"
            ));
        }
        for (seam, crates) in &self.seams {
            if crates.is_empty() {
                problems.push(format!("the Seams row {seam} names no crate in backticks"));
            }
        }
        let named = self
            .seams
            .values()
            .flatten()
            .chain(
                self.depends
                    .values()
                    .chain(self.dev.values())
                    .flatten()
                    .map(|edge| &edge.name),
            )
            .chain(&self.launchers)
            .chain(self.exceptions.iter().flat_map(|(_, targets)| targets))
            .chain(
                self.exceptions
                    .iter()
                    .map(|(name, _)| name)
                    .filter(|name| *name != "any crate"),
            );
        for name in named {
            if !packages.contains_key(name) || self.layer(name).is_none() {
                problems.push(format!(
                    "{name}: named in {ARCHITECTURE}, not a workspace member in a layer"
                ));
            }
        }
        problems
    }

    fn layer(&self, name: &str) -> Option<usize> {
        self.layers.get(name).copied().flatten()
    }

    /// Every crate a Seams row names: the adapters and the UI-language crates.
    fn seam_crates(&self) -> BTreeSet<&str> {
        self.seams.values().flatten().map(String::as_str).collect()
    }

    /// The crates `name` reaches through Depends on edges, planned included.
    fn closure(&self, name: &str) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut pending = vec![name.to_owned()];
        while let Some(next) = pending.pop() {
            for edge in self.depends.get(&next).into_iter().flatten() {
                if seen.insert(edge.name.clone()) {
                    pending.push(edge.name.clone());
                }
            }
        }
        seen
    }
}

/// Fails with every problem found, one per line.
fn assert_none(problems: Vec<String>) {
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// The repository's architecture, checked against the workspace, and the workspace's packages.
fn workspace() -> (Architecture, BTreeMap<String, Package>) {
    let packages = metadata();
    let architecture = Architecture::parse(&read(ARCHITECTURE));
    assert_none(architecture.validate(&packages));
    (architecture, packages)
}

/// The rules docs/architecture.md and README.md follow, each returning the problems it finds.
mod rules {
    use super::{Architecture, Edge, Package, README_LAYERS, names, table};
    use std::collections::{BTreeMap, BTreeSet};

    /// Every workspace member has one layer, or is outside the layers as a test-only package with
    /// no dependency row; every layered crate has one dependency row.
    pub fn every_member_has_a_layer(
        architecture: &Architecture,
        packages: &BTreeMap<String, Package>,
    ) -> Vec<String> {
        let mut problems = Vec::new();
        for (name, package) in packages {
            match architecture.layers.get(name) {
                None => problems.push(format!(
                    "{name}: in the workspace, in no Layers row of docs/architecture.md"
                )),
                Some(None) => {
                    if package.publish {
                        problems.push(format!(
                            "{name}: outside the layers, so it needs `publish = false`"
                        ));
                    }
                    if architecture.depends.contains_key(name) {
                        problems.push(format!(
                            "{name}: outside the layers, so it has no dependency row"
                        ));
                    }
                }
                Some(Some(_)) => {
                    if !architecture.depends.contains_key(name) {
                        problems.push(format!("{name}: in a layer, with no dependency row"));
                    }
                }
            }
        }
        for name in architecture
            .layers
            .keys()
            .chain(architecture.depends.keys())
        {
            if !packages.contains_key(name) {
                problems.push(format!(
                    "{name}: in docs/architecture.md, not in the workspace"
                ));
            }
        }
        problems
    }

    /// The dependency table and Cargo list the same edges, of the same kind, with the same
    /// features.
    pub fn the_table_lists_every_edge(
        architecture: &Architecture,
        packages: &BTreeMap<String, Package>,
    ) -> Vec<String> {
        let mut problems = Vec::new();
        for (name, package) in packages {
            if architecture.layer(name).is_none() {
                continue;
            }
            for (kind, table) in [
                ("normal", &architecture.depends),
                ("dev", &architecture.dev),
            ] {
                let cargo = package.dependencies.get(kind).cloned().unwrap_or_default();
                let listed: Vec<&Edge> = table.get(name).into_iter().flatten().collect();
                for (target, optional) in &cargo {
                    if architecture.layers.get(target) == Some(&None) {
                        problems.push(format!(
                            "{name} -> {target} ({kind}): depends on a package outside the layers"
                        ));
                    }
                    match listed.iter().find(|edge| &edge.name == target) {
                        None => problems.push(format!(
                            "{name} -> {target} ({kind}): in Cargo.toml, not in docs/architecture.md"
                        )),
                        Some(edge) if edge.planned => problems.push(format!(
                            "{name} -> {target} ({kind}): marked planned in docs/architecture.md, already in Cargo.toml"
                        )),
                        Some(edge) => match (edge.features.as_slice(), optional) {
                            ([], true) => problems.push(format!(
                                "{name} -> {target} ({kind}): optional in Cargo.toml, so the table names its feature"
                            )),
                            ([feature, ..], false) => problems.push(format!(
                                "{name} -> {target} ({kind}): not optional in Cargo.toml, yet the table puts it behind `{feature}`"
                            )),
                            (features, true) => {
                                for feature in features {
                                    let enables = package.features.get(feature).cloned().unwrap_or_default();
                                    if !enables.contains(&format!("dep:{target}")) {
                                        problems.push(format!("{name} -> {target} ({kind}): feature `{feature}` doesn't add it"));
                                    }
                                }
                            }
                            ([], false) => {}
                        },
                    }
                }
                for edge in listed {
                    if !edge.planned && !cargo.contains_key(&edge.name) {
                        problems.push(format!(
                            "{name} -> {} ({kind}): in docs/architecture.md, not in Cargo.toml",
                            edge.name
                        ));
                    }
                }
            }
        }
        problems
    }

    /// A crate's layer is one more than the deepest crate it depends on, planned included.
    pub fn layers_are_depths(
        architecture: &Architecture,
        _: &BTreeMap<String, Package>,
    ) -> Vec<String> {
        let mut problems = Vec::new();
        for (name, edges) in &architecture.depends {
            let Some(layer) = architecture.layer(name) else {
                continue;
            };
            let depth = edges
                .iter()
                .map(|edge| architecture.layer(&edge.name).map_or(0, |layer| layer + 1))
                .max()
                .unwrap_or(0);
            if layer != depth {
                problems.push(format!(
                    "{name}: in layer {layer}, but its dependencies put it in {depth}"
                ));
            }
        }
        problems
    }

    /// A dev-dependency on the same or a higher layer is one the exceptions table lists, and every
    /// exception there is a dev-dependency the table has.
    pub fn dev_edges_follow_the_layers(
        architecture: &Architecture,
        _: &BTreeMap<String, Package>,
    ) -> Vec<String> {
        let mut problems = Vec::new();
        for (name, edges) in &architecture.dev {
            let Some(layer) = architecture.layer(name) else {
                continue;
            };
            for edge in edges {
                let target = architecture.layer(&edge.name).unwrap_or(0);
                if target < layer {
                    continue;
                }
                let excepted = architecture.exceptions.iter().any(|(crate_name, targets)| {
                    targets.contains(&edge.name)
                        && (crate_name == name
                            || (crate_name == "any crate"
                                && !architecture.closure(&edge.name).contains(name)))
                });
                if !excepted {
                    problems.push(format!(
                        "{name} -> {} (dev): layer {target} from layer {layer}, and no row of the exceptions table allows it",
                        edge.name
                    ));
                }
            }
        }
        for (crate_name, targets) in &architecture.exceptions {
            for target in targets {
                let listed = architecture.dev.iter().any(|(name, edges)| {
                    (crate_name == "any crate" || crate_name == name)
                        && edges.iter().any(|edge| &edge.name == target)
                });
                if !listed {
                    problems.push(format!(
                        "exception {crate_name} -> {target}: no such dev-dependency in the table"
                    ));
                }
                if crate_name != "any crate"
                    && architecture.layer(target) < architecture.layer(crate_name)
                {
                    problems.push(format!(
                        "exception {crate_name} -> {target}: points to a lower layer, which needs no exception"
                    ));
                }
            }
        }
        problems
    }

    /// Among layered crates, only launchers can depend on an adapter.
    pub fn nothing_depends_on_an_adapter(
        architecture: &Architecture,
        packages: &BTreeMap<String, Package>,
    ) -> Vec<String> {
        let adapters: BTreeSet<&str> = ["Host", "Renderer"]
            .iter()
            .flat_map(|seam| {
                architecture
                    .seams
                    .get(*seam)
                    .unwrap_or_else(|| panic!("no {seam} row in Seams"))
            })
            .map(String::as_str)
            .collect();
        assert!(!adapters.is_empty(), "the Seams table names no adapter");
        forbidden_edges(
            architecture,
            packages,
            |name, target| !architecture.launchers.contains(name) && adapters.contains(target),
            "only launchers in the layers may depend on an adapter",
        )
    }

    /// A launcher is an entry point for apps outside the layers.
    pub fn nothing_depends_on_a_launcher(
        architecture: &Architecture,
        packages: &BTreeMap<String, Package>,
    ) -> Vec<String> {
        forbidden_edges(
            architecture,
            packages,
            |_, target| architecture.launchers.contains(target),
            "no crate in the layers may depend on a launcher",
        )
    }

    /// Checks both normal and dev edges from layered crates.
    fn forbidden_edges(
        architecture: &Architecture,
        packages: &BTreeMap<String, Package>,
        forbidden: impl Fn(&str, &str) -> bool,
        reason: &str,
    ) -> Vec<String> {
        let mut problems = Vec::new();
        for (name, package) in packages {
            if architecture.layer(name).is_none() {
                continue;
            }
            for (kind, targets) in &package.dependencies {
                for target in targets.keys() {
                    if forbidden(name, target) {
                        problems.push(format!("{name} -> {target} ({kind}): {reason}"));
                    }
                }
            }
        }
        problems
    }

    /// The facade depends without a feature on no seam's crate, and its default features add none.
    pub fn the_facade_adds_no_seam_by_default(
        architecture: &Architecture,
        packages: &BTreeMap<String, Package>,
    ) -> Vec<String> {
        let facade = &packages["artic"];
        let seams = architecture.seam_crates();
        let mut problems = Vec::new();
        for (target, optional) in facade.dependencies.get("normal").into_iter().flatten() {
            if *optional {
                continue;
            }
            if seams.contains(target.as_str()) {
                problems.push(format!(
                    "artic -> {target}: a seam's crate, so it comes with a feature"
                ));
            }
        }
        let mut pending = vec!["default".to_owned()];
        let mut seen = BTreeSet::new();
        while let Some(feature) = pending.pop() {
            for enabled in facade.features.get(&feature).into_iter().flatten() {
                let added = match (enabled.strip_prefix("dep:"), enabled.split_once('/')) {
                    (Some(target), _) => Some(target),
                    (None, Some((target, _))) if !target.ends_with('?') => Some(target),
                    (None, Some(_)) => None,
                    (None, None) => {
                        if seen.insert(enabled.clone()) {
                            pending.push(enabled.clone());
                        }
                        None
                    }
                };
                if let Some(target) = added.filter(|target| seams.contains(target)) {
                    problems.push(format!(
                        "artic's default features add {target}, a seam's crate"
                    ));
                }
            }
        }
        problems
    }

    /// The README's table of crates and layers, in `readme`, agrees with docs/architecture.md.
    pub fn readme_layers_match(architecture: &Architecture, readme: &str) {
        let rows = table(readme, "README.md", README_LAYERS);
        let readme: BTreeMap<String, Option<usize>> = rows
            .iter()
            .map(|row| (names(&row[1]).concat(), row[0].parse().ok()))
            .collect();
        assert_eq!(readme.len(), rows.len(), "README.md lists a crate twice");
        let layered: BTreeMap<String, Option<usize>> = architecture
            .layers
            .iter()
            .filter(|(_, layer)| layer.is_some())
            .map(|(name, layer)| (name.clone(), *layer))
            .collect();
        assert_eq!(
            readme, layered,
            "README.md's crates and layers differ from docs/architecture.md's"
        );
    }
}

// A cell lists crates with optional qualifiers: planned with an issue, each feature that adds it,
// or both.
#[test]
fn cells_read_planned_and_feature_edges() {
    let edge = |name: &str, planned: bool, features: &[&str]| Edge {
        name: name.to_owned(),
        planned,
        features: features.iter().copied().map(str::to_owned).collect(),
    };

    assert_eq!(
        cell(
            "`a`, `b` (planned #5), `c` (feature `x`), `d` (planned #6, feature `y`), `e` (planned), `f` (feature `x`, feature `y`)"
        ),
        Ok(vec![
            edge("a", false, &[]),
            edge("b", true, &[]),
            edge("c", false, &["x"]),
            edge("d", true, &["y"]),
            edge("e", true, &[]),
            edge("f", false, &["x", "y"]),
        ])
    );
    assert_eq!(cell("none"), Ok(Vec::new()));
}

// Prose in a cell is an error, so notes can't creep back into the table.
#[test]
fn an_unknown_qualifier_is_an_error() {
    assert!(cell("`a` (data only)").is_err());
    assert!(cell("`a` with the `x` feature").is_err());
    assert!(cell("`a` (planned #)").is_err());
}

// The workspace and docs/architecture.md follow rules::every_member_has_a_layer.
#[test]
fn every_member_has_a_layer() {
    let (architecture, packages) = workspace();
    assert_none(rules::every_member_has_a_layer(&architecture, &packages));
}

// The workspace and docs/architecture.md follow rules::the_table_lists_every_edge.
#[test]
fn the_table_lists_every_edge() {
    let (architecture, packages) = workspace();
    assert_none(rules::the_table_lists_every_edge(&architecture, &packages));
}

// docs/architecture.md follows rules::layers_are_depths.
#[test]
fn layers_are_depths() {
    let (architecture, packages) = workspace();
    assert_none(rules::layers_are_depths(&architecture, &packages));
}

// docs/architecture.md follows rules::dev_edges_follow_the_layers.
#[test]
fn dev_edges_follow_the_layers() {
    let (architecture, packages) = workspace();
    assert_none(rules::dev_edges_follow_the_layers(&architecture, &packages));
}

// The workspace follows rules::nothing_depends_on_an_adapter.
#[test]
fn nothing_depends_on_an_adapter() {
    let (architecture, packages) = workspace();
    assert_none(rules::nothing_depends_on_an_adapter(
        &architecture,
        &packages,
    ));
}

// The workspace follows rules::nothing_depends_on_a_launcher.
#[test]
fn nothing_depends_on_a_launcher() {
    let (architecture, packages) = workspace();
    assert_none(rules::nothing_depends_on_a_launcher(
        &architecture,
        &packages,
    ));
}

// The facade follows rules::the_facade_adds_no_seam_by_default. That it uses every crate it depends
// on, by re-exporting it or in its own code, is rustc's `unused_crate_dependencies`, which its
// library denies.
#[test]
fn the_facade_adds_no_seam_by_default() {
    let (architecture, packages) = workspace();
    assert_none(rules::the_facade_adds_no_seam_by_default(
        &architecture,
        &packages,
    ));
}

// README.md follows rules::readme_layers_match.
#[test]
fn readme_layers_match() {
    let (architecture, _) = workspace();
    rules::readme_layers_match(&architecture, &read("README.md"));
}

// A blank line inside a table is an error, not the table's end, so no row is dropped unseen.
#[test]
#[should_panic(expected = "blank line inside the table headed | A | B | in doc.md")]
fn a_blank_line_inside_a_table_is_an_error() {
    table(
        "| A | B |\n| --- | --- |\n| 1 | 2 |\n\n| 3 | 4 |\n",
        "doc.md",
        "| A | B |",
    );
}

// A row with fewer cells than the header is an error naming the row.
#[test]
#[should_panic(expected = "doc.md: `| 1 |` has 1 cells; the table headed | A | B | has 2")]
fn a_short_row_is_an_error() {
    table("| A | B |\n| --- | --- |\n| 1 |\n", "doc.md", "| A | B |");
}

// A header must be followed by its separator, so a table without one doesn't lose its first row.
#[test]
#[should_panic(
    expected = "doc.md: the table headed | A | B | has `| 1 | 2 |` where its separator should be"
)]
fn a_missing_separator_is_an_error() {
    table("| A | B |\n| 1 | 2 |\n| 3 | 4 |\n", "doc.md", "| A | B |");
}

/// A document with the four tables, which every rule passes against [`fixture_packages`].
const FIXTURE_ARCHITECTURE: &str = "\
| Seam | Interface | v1 |
| --- | --- | --- |
| Host | `Host` | `winit` |
| Renderer | `Renderer` | `vello` |
| UI language | `Language` | `lang` |

Layers:

| Layer | Crates | Role |
| --- | --- | --- |
| 0 | `core`, `ident` | Foundations |
| 1 | `testing`, `lang`, `macros`, `winit`, `vello` | Test helpers, the UI language, macros and the adapters |
| 2 | `view`, `style`, `launch`, `other` | Views, styles and launchers |
| 3 | `artic` | The facade |
| outside | `examples`, `fixture` | Test-only packages |

Launchers:

| Launcher | Target |
| --- | --- |
| `launch` | Desktop |
| `other` | Mobile |

Dependencies:

| Crate | Depends on | Dev-dependencies |
| --- | --- | --- |
| `core` | none | none |
| `ident` | none | none |
| `testing` | `core` | none |
| `lang` | `core` | `testing` |
| `macros` | `ident` | `lang` |
| `winit` | `core` | none |
| `vello` | `core` | none |
| `launch` | `winit` | `vello` |
| `other` | `vello` | none |
| `view` | `core`, `lang`, `ident` (planned) | none |
| `style` | `core`, `macros` (planned #2) | none |
| `artic` | `view`, `style`, `lang` (feature `ui`, feature `full`) | `core` |

Exceptions:

| Crate | Dev-depends on | Why |
| --- | --- | --- |
| any crate | `testing` | Tests use it. |
| `macros` | `lang` | Its tests use the language. |
";

/// The README table that matches [`FIXTURE_ARCHITECTURE`].
const FIXTURE_README: &str = "\
| Layer | Crate | Responsibility |
| --- | --- | --- |
| 0 | `core` | Foundations |
| 0 | `ident` | Identifiers |
| 1 | `testing` | Test helpers |
| 1 | `lang` | The UI language |
| 1 | `macros` | Macros |
| 1 | `winit` | The host adapter |
| 1 | `vello` | The renderer adapter |
| 2 | `view` | Views |
| 2 | `style` | Styles |
| 2 | `launch` | Desktop launcher |
| 2 | `other` | Mobile launcher |
| 3 | `artic` | The facade |
";

/// Every rule [`Fixture::problems`] runs, by name.
const RULES: [&str; 9] = [
    "validate",
    "every_member_has_a_layer",
    "the_table_lists_every_edge",
    "layers_are_depths",
    "dev_edges_follow_the_layers",
    "nothing_depends_on_an_adapter",
    "nothing_depends_on_a_launcher",
    "the_facade_adds_no_seam_by_default",
    "readme_layers_match",
];

/// A published package with no dependencies or features.
fn package() -> Package {
    Package {
        publish: true,
        dependencies: BTreeMap::new(),
        features: BTreeMap::new(),
    }
}

impl Package {
    /// The package with `publish = false`.
    fn unpublished(mut self) -> Package {
        self.publish = false;
        self
    }

    /// The package with `targets` as required dependencies of `kind`.
    fn depends(mut self, kind: &'static str, targets: &[&str]) -> Package {
        let dependencies = self.dependencies.entry(kind).or_default();
        for target in targets {
            dependencies.insert((*target).to_owned(), false);
        }
        self
    }

    /// The package with `target` as an optional normal dependency.
    fn optional(mut self, target: &str) -> Package {
        self.dependencies
            .entry("normal")
            .or_default()
            .insert(target.to_owned(), true);
        self
    }

    /// The package with `feature`, which enables `enables`.
    fn feature(mut self, feature: &str, enables: &[&str]) -> Package {
        self.features.insert(
            feature.to_owned(),
            enables.iter().copied().map(str::to_owned).collect(),
        );
        self
    }
}

/// The workspace [`FIXTURE_ARCHITECTURE`] describes: an outside package depends on an adapter and
/// dev-depends on another outside package, and the facade's default features nest and name a seam's
/// crate only as `lang?/std`.
fn fixture_packages() -> BTreeMap<String, Package> {
    BTreeMap::from([
        ("core".to_owned(), package()),
        ("ident".to_owned(), package()),
        ("testing".to_owned(), package().depends("normal", &["core"])),
        (
            "lang".to_owned(),
            package()
                .depends("normal", &["core"])
                .depends("dev", &["testing"]),
        ),
        (
            "macros".to_owned(),
            package()
                .depends("normal", &["ident"])
                .depends("dev", &["lang"]),
        ),
        ("winit".to_owned(), package().depends("normal", &["core"])),
        ("vello".to_owned(), package().depends("normal", &["core"])),
        (
            "view".to_owned(),
            package().depends("normal", &["core", "lang"]),
        ),
        ("style".to_owned(), package().depends("normal", &["core"])),
        (
            "launch".to_owned(),
            package()
                .depends("normal", &["winit"])
                .depends("dev", &["vello"]),
        ),
        ("other".to_owned(), package().depends("normal", &["vello"])),
        (
            "artic".to_owned(),
            package()
                .depends("normal", &["view", "style"])
                .optional("lang")
                .depends("dev", &["core"])
                .feature("default", &["std"])
                .feature("std", &["view/std", "lang?/std"])
                .feature("ui", &["dep:lang"])
                .feature("full", &["ui", "dep:lang"]),
        ),
        (
            "examples".to_owned(),
            package()
                .unpublished()
                .depends("normal", &["artic", "winit", "vello", "launch"])
                .depends("dev", &["fixture"]),
        ),
        ("fixture".to_owned(), package().unpublished()),
    ])
}

/// The base fixture with the changes one case makes.
struct Fixture {
    architecture: Architecture,
    packages: BTreeMap<String, Package>,
}

impl Fixture {
    fn new() -> Fixture {
        Fixture {
            architecture: Architecture::parse(FIXTURE_ARCHITECTURE),
            packages: fixture_packages(),
        }
    }

    fn architecture(mut self, change: impl FnOnce(&mut Architecture)) -> Fixture {
        change(&mut self.architecture);
        self
    }

    fn packages(mut self, change: impl FnOnce(&mut BTreeMap<String, Package>)) -> Fixture {
        change(&mut self.packages);
        self
    }

    /// The fixture with the package `name` replaced by what `change` makes of it.
    fn package(self, name: &str, change: impl FnOnce(Package) -> Package) -> Fixture {
        self.packages(|packages| {
            let package = packages
                .remove(name)
                .unwrap_or_else(|| panic!("no package {name}"));
            packages.insert(name.to_owned(), change(package));
        })
    }

    /// Every rule's problems, keyed by its name; `readme_layers_match` gives its panic's first
    /// line.
    fn problems(&self) -> BTreeMap<&'static str, Vec<String>> {
        let (architecture, packages) = (&self.architecture, &self.packages);
        let readme = panic_message(|| rules::readme_layers_match(architecture, FIXTURE_README))
            .map(|message| message.lines().next().unwrap_or_default().to_owned());
        BTreeMap::from([
            ("validate", architecture.validate(packages)),
            (
                "every_member_has_a_layer",
                rules::every_member_has_a_layer(architecture, packages),
            ),
            (
                "the_table_lists_every_edge",
                rules::the_table_lists_every_edge(architecture, packages),
            ),
            (
                "layers_are_depths",
                rules::layers_are_depths(architecture, packages),
            ),
            (
                "dev_edges_follow_the_layers",
                rules::dev_edges_follow_the_layers(architecture, packages),
            ),
            (
                "nothing_depends_on_an_adapter",
                rules::nothing_depends_on_an_adapter(architecture, packages),
            ),
            (
                "nothing_depends_on_a_launcher",
                rules::nothing_depends_on_a_launcher(architecture, packages),
            ),
            (
                "the_facade_adds_no_seam_by_default",
                rules::the_facade_adds_no_seam_by_default(architecture, packages),
            ),
            ("readme_layers_match", readme.into_iter().collect()),
        ])
    }
}

/// The problems of a fixture where only the rules in `fired` find any, each the lines given.
fn fired(fired: &[(&'static str, &[&str])]) -> BTreeMap<&'static str, Vec<String>> {
    let mut problems: BTreeMap<&'static str, Vec<String>> =
        RULES.iter().map(|rule| (*rule, Vec::new())).collect();
    for (rule, lines) in fired {
        let lines = lines.iter().copied().map(str::to_owned).collect();
        assert!(
            problems.insert(*rule, lines).is_some(),
            "{rule} isn't a rule"
        );
    }
    problems
}

/// The message `check` panics with, or none when it returns.
fn panic_message(check: impl FnOnce() + std::panic::UnwindSafe) -> Option<String> {
    let payload = std::panic::catch_unwind(check).err()?;
    Some(
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| {
                payload
                    .downcast_ref::<&str>()
                    .map(|message| (*message).to_owned())
            })
            .unwrap_or_default(),
    )
}

/// `text` with its one occurrence of `from` replaced by `to`.
fn edited(text: &str, from: &str, to: &str) -> String {
    assert_eq!(
        text.matches(from).count(),
        1,
        "`{from}` occurs once in the fixture"
    );
    text.replacen(from, to, 1)
}

/// The edges a table cell lists, for a case to add.
fn edges(text: &str) -> Vec<Edge> {
    cell(text).expect("a valid cell")
}

const GHOST: &str = "ghost: named in docs/architecture.md, not a workspace member in a layer";
const README_DIFFERS: &str = "assertion `left == right` failed: README.md's crates and layers differ from docs/architecture.md's";

// The base fixture holds every shape the rules allow, and no rule finds a problem in it.
#[test]
fn the_base_fixture_passes_every_rule() {
    assert_eq!(Fixture::new().problems(), fired(&[]));
}

// A Seams table with a row other than Host, Renderer and UI language is reported.
#[test]
fn validate_reports_another_seams_row() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .seams
                .insert("Network".to_owned(), vec!["core".to_owned()]);
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "validate",
            &[
                "the Seams table has rows [\"Host\", \"Network\", \"Renderer\", \"UI language\"], not Host, Renderer and UI language"
            ]
        )])
    );
}

// A Seams row that names no crate is reported.
#[test]
fn validate_reports_an_empty_seams_row() {
    let problems = Fixture::new()
        .architecture(|architecture| architecture.seams.get_mut("UI language").unwrap().clear())
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "validate",
            &["the Seams row UI language names no crate in backticks"]
        )])
    );
}

// A crate a Seams row names that isn't a workspace member is reported.
#[test]
fn validate_reports_a_seam_crate_outside_the_workspace() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .seams
                .get_mut("UI language")
                .unwrap()
                .push("ghost".to_owned())
        })
        .problems();

    assert_eq!(problems, fired(&[("validate", &[GHOST])]));
}

// A Depends on edge to a crate that isn't a workspace member is reported.
#[test]
fn validate_reports_an_edge_outside_the_workspace() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .depends
                .get_mut("view")
                .unwrap()
                .extend(edges("`ghost` (planned)"))
        })
        .problems();

    assert_eq!(problems, fired(&[("validate", &[GHOST])]));
}

// A dev edge to a crate that isn't a workspace member is reported.
#[test]
fn validate_reports_a_dev_edge_outside_the_workspace() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .dev
                .get_mut("view")
                .unwrap()
                .extend(edges("`ghost` (planned)"))
        })
        .problems();

    assert_eq!(problems, fired(&[("validate", &[GHOST])]));
}

// An exception's target that isn't a workspace member is reported, with the exception itself.
#[test]
fn validate_reports_an_exception_target_outside_the_workspace() {
    let problems = Fixture::new()
        .architecture(|architecture| architecture.exceptions[1].1.push("ghost".to_owned()))
        .problems();

    assert_eq!(
        problems,
        fired(&[
            ("validate", &[GHOST]),
            (
                "dev_edges_follow_the_layers",
                &[
                    "exception macros -> ghost: no such dev-dependency in the table",
                    "exception macros -> ghost: points to a lower layer, which needs no exception",
                ]
            ),
        ])
    );
}

// An exception's crate that isn't a workspace member is reported, with the exception itself.
#[test]
fn validate_reports_an_exception_crate_outside_the_workspace() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .exceptions
                .push(("ghost".to_owned(), vec!["testing".to_owned()]));
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[
            ("validate", &[GHOST]),
            (
                "dev_edges_follow_the_layers",
                &["exception ghost -> testing: no such dev-dependency in the table"]
            ),
        ])
    );
}

// A member outside the layers that a table names is reported.
#[test]
fn validate_reports_an_outside_member_a_table_names() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .seams
                .get_mut("UI language")
                .unwrap()
                .push("fixture".to_owned())
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "validate",
            &["fixture: named in docs/architecture.md, not a workspace member in a layer"]
        )])
    );
}

// A crate a table names that has a layer but isn't a workspace member is reported.
#[test]
fn validate_reports_a_layered_name_outside_the_workspace() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture.layers.insert("ghost".to_owned(), Some(0));
            architecture
                .depends
                .get_mut("view")
                .unwrap()
                .extend(edges("`ghost` (planned)"));
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[
            ("validate", &[GHOST]),
            (
                "every_member_has_a_layer",
                &["ghost: in docs/architecture.md, not in the workspace"]
            ),
            ("readme_layers_match", &[README_DIFFERS]),
        ])
    );
}

// A member in no Layers row is reported.
#[test]
fn a_member_with_no_layer_is_reported() {
    let problems = Fixture::new()
        .packages(|packages| {
            packages.insert("stray".to_owned(), package());
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "every_member_has_a_layer",
            &["stray: in the workspace, in no Layers row of docs/architecture.md"]
        )])
    );
}

// A package outside the layers that can be published is reported.
#[test]
fn an_outside_package_needs_publish_false() {
    let problems = Fixture::new()
        .package("fixture", |mut package| {
            package.publish = true;
            package
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "every_member_has_a_layer",
            &["fixture: outside the layers, so it needs `publish = false`"]
        )])
    );
}

// A layered crate with no dependency row is reported.
#[test]
fn a_layered_crate_needs_a_dependency_row() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture.depends.remove("ident");
            architecture.dev.remove("ident");
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "every_member_has_a_layer",
            &["ident: in a layer, with no dependency row"]
        )])
    );
}

// A dependency row for a package outside the layers is reported, and no rule reads its edges.
#[test]
fn an_outside_package_has_no_dependency_row() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .depends
                .insert("fixture".to_owned(), edges("`core`"));
            architecture
                .dev
                .insert("fixture".to_owned(), edges("`artic`"));
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "every_member_has_a_layer",
            &["fixture: outside the layers, so it has no dependency row"]
        )])
    );
}

// A dependency row for a crate that isn't a workspace member is reported.
#[test]
fn a_dependency_row_for_a_non_member_is_reported() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture.depends.insert("ghost".to_owned(), Vec::new());
            architecture.dev.insert("ghost".to_owned(), Vec::new());
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "every_member_has_a_layer",
            &["ghost: in docs/architecture.md, not in the workspace"]
        )])
    );
}

// A Layers entry for a crate that isn't a workspace member is reported.
#[test]
fn a_layers_entry_for_a_non_member_is_reported() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture.layers.insert("ghost".to_owned(), None);
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "every_member_has_a_layer",
            &["ghost: in docs/architecture.md, not in the workspace"]
        )])
    );
}

// An edge in Cargo that the table doesn't list is reported.
#[test]
fn an_edge_missing_from_the_table_is_reported() {
    let problems = Fixture::new()
        .package("style", |package| package.depends("normal", &["ident"]))
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "the_table_lists_every_edge",
            &["style -> ident (normal): in Cargo.toml, not in docs/architecture.md"]
        )])
    );
}

// An edge the table lists that Cargo doesn't have is reported.
#[test]
fn an_edge_missing_from_cargo_is_reported() {
    let problems = Fixture::new()
        .package("view", |mut package| {
            package
                .dependencies
                .get_mut("normal")
                .unwrap()
                .remove("lang");
            package
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "the_table_lists_every_edge",
            &["view -> lang (normal): in docs/architecture.md, not in Cargo.toml"]
        )])
    );
}

// An edge of the other kind in Cargo is reported under both kinds.
#[test]
fn an_edge_of_the_wrong_kind_is_reported() {
    let problems = Fixture::new()
        .package("testing", |mut package| {
            package.dependencies.remove("normal");
            package.depends("dev", &["core"])
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "the_table_lists_every_edge",
            &[
                "testing -> core (normal): in docs/architecture.md, not in Cargo.toml",
                "testing -> core (dev): in Cargo.toml, not in docs/architecture.md",
            ]
        )])
    );
}

// A layered crate's edge to a package outside the layers is reported, besides being unlisted.
#[test]
fn an_edge_to_an_outside_package_is_reported() {
    let problems = Fixture::new()
        .package("view", |package| package.depends("normal", &["fixture"]))
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "the_table_lists_every_edge",
            &[
                "view -> fixture (normal): depends on a package outside the layers",
                "view -> fixture (normal): in Cargo.toml, not in docs/architecture.md",
            ]
        )])
    );
}

// A planned edge that Cargo already has is reported.
#[test]
fn a_planned_edge_already_in_cargo_is_reported() {
    let problems = Fixture::new()
        .package("view", |package| package.depends("normal", &["ident"]))
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "the_table_lists_every_edge",
            &[
                "view -> ident (normal): marked planned in docs/architecture.md, already in Cargo.toml"
            ]
        )])
    );
}

// An optional dependency whose cell names no feature is reported.
#[test]
fn an_optional_edge_needs_a_feature() {
    let problems = Fixture::new()
        .package("view", |package| package.optional("lang"))
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "the_table_lists_every_edge",
            &["view -> lang (normal): optional in Cargo.toml, so the table names its feature"]
        )])
    );
}

// A cell that puts a required dependency behind a feature is reported.
#[test]
fn a_required_edge_has_no_feature() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture.depends.get_mut("style").unwrap()[0]
                .features
                .push("std".to_owned())
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "the_table_lists_every_edge",
            &[
                "style -> core (normal): not optional in Cargo.toml, yet the table puts it behind `std`"
            ]
        )])
    );
}

// Every feature a cell names adds the dependency, the second as well as the first.
#[test]
fn each_feature_a_cell_names_adds_the_edge() {
    let problems = Fixture::new()
        .package("artic", |package| package.feature("full", &["ui"]))
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "the_table_lists_every_edge",
            &["artic -> lang (normal): feature `full` doesn't add it"]
        )])
    );
}

// A crate one layer deeper than its dependencies put it is reported.
#[test]
fn a_layer_too_deep_is_reported() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture.layers.insert("artic".to_owned(), Some(4));
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[
            (
                "layers_are_depths",
                &["artic: in layer 4, but its dependencies put it in 3"]
            ),
            ("readme_layers_match", &[README_DIFFERS]),
        ])
    );
}

// A crate one layer shallower than its deepest dependency, which isn't its first, is reported.
#[test]
fn a_layer_too_shallow_is_reported() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture.layers.insert("view".to_owned(), Some(1));
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[
            (
                "layers_are_depths",
                &["view: in layer 1, but its dependencies put it in 2"]
            ),
            ("readme_layers_match", &[README_DIFFERS]),
        ])
    );
}

// A deeper dependency listed last sets the depth, planned or not.
#[test]
fn the_deepest_dependency_sets_the_depth_wherever_it_is_listed() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .depends
                .get_mut("macros")
                .unwrap()
                .extend(edges("`view` (planned)"))
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "layers_are_depths",
            &["macros: in layer 1, but its dependencies put it in 3"]
        )])
    );
}

// A dev edge to a higher layer that no exception allows is reported.
#[test]
fn a_dev_edge_up_needs_an_exception() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .dev
                .get_mut("view")
                .unwrap()
                .extend(edges("`artic` (planned)"))
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "dev_edges_follow_the_layers",
            &[
                "view -> artic (dev): layer 3 from layer 2, and no row of the exceptions table allows it"
            ]
        )])
    );
}

// A dev edge within one layer needs an exception too.
#[test]
fn a_dev_edge_within_a_layer_needs_an_exception() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .dev
                .get_mut("style")
                .unwrap()
                .extend(edges("`view` (planned)"))
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "dev_edges_follow_the_layers",
            &[
                "style -> view (dev): layer 2 from layer 2, and no row of the exceptions table allows it"
            ]
        )])
    );
}

// An exception with no dev-dependency behind it is reported.
#[test]
fn an_exception_needs_its_dev_edge() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .exceptions
                .push(("view".to_owned(), vec!["artic".to_owned()]));
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "dev_edges_follow_the_layers",
            &["exception view -> artic: no such dev-dependency in the table"]
        )])
    );
}

// An exception for a dev edge down the layers, which needs none, is reported.
#[test]
fn an_exception_pointing_down_is_reported() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .exceptions
                .push(("artic".to_owned(), vec!["core".to_owned()]));
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "dev_edges_follow_the_layers",
            &["exception artic -> core: points to a lower layer, which needs no exception"]
        )])
    );
}

// An `any crate` exception doesn't allow a dev edge to a crate that depends back on the
// dev-dependent.
#[test]
fn an_any_crate_exception_skips_crates_its_target_depends_on() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .dev
                .get_mut("core")
                .unwrap()
                .extend(edges("`testing` (planned)"))
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "dev_edges_follow_the_layers",
            &[
                "core -> testing (dev): layer 1 from layer 0, and no row of the exceptions table allows it"
            ]
        )])
    );
}

// An `any crate` exception doesn't allow a dev edge to a crate that reaches the dev-dependent
// through more than one edge, planned ones included.
#[test]
fn an_any_crate_exception_skips_crates_its_target_reaches_indirectly() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture
                .dev
                .get_mut("ident")
                .unwrap()
                .extend(edges("`style` (planned)"));
            architecture.exceptions[0].1.push("style".to_owned());
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "dev_edges_follow_the_layers",
            &[
                "ident -> style (dev): layer 2 from layer 0, and no row of the exceptions table allows it"
            ]
        )])
    );
}

// An unlisted launcher loses the adapter exception for both kinds of dependency.
#[test]
fn a_launcher_missing_from_the_table_is_reported() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture.launchers.remove("launch");
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "nothing_depends_on_an_adapter",
            &[
                "launch -> vello (dev): only launchers in the layers may depend on an adapter",
                "launch -> winit (normal): only launchers in the layers may depend on an adapter"
            ]
        )])
    );
}

// The launcher rule applies to normal and dev edges, even from another launcher.
#[test]
fn edges_to_a_launcher_are_reported() {
    let problems = Fixture::new()
        .package("view", |package| package.depends("normal", &["launch"]))
        .package("other", |package| package.depends("dev", &["launch"]))
        .problems();

    assert_eq!(
        problems,
        fired(&[
            (
                "the_table_lists_every_edge",
                &[
                    "other -> launch (dev): in Cargo.toml, not in docs/architecture.md",
                    "view -> launch (normal): in Cargo.toml, not in docs/architecture.md"
                ]
            ),
            (
                "nothing_depends_on_a_launcher",
                &[
                    "other -> launch (dev): no crate in the layers may depend on a launcher",
                    "view -> launch (normal): no crate in the layers may depend on a launcher"
                ]
            ),
        ])
    );
}

// A launcher must be a workspace member in a layer.
#[test]
fn validate_reports_an_unknown_launcher() {
    let problems = Fixture::new()
        .architecture(|architecture| {
            architecture.launchers.insert("ghost".to_owned());
        })
        .problems();

    assert_eq!(problems, fired(&[("validate", &[GHOST])]));
}

// A layered crate's normal dependency on an adapter is reported.
#[test]
fn a_normal_edge_to_an_adapter_is_reported() {
    let problems = Fixture::new()
        .package("view", |package| package.depends("normal", &["winit"]))
        .problems();

    assert_eq!(
        problems,
        fired(&[
            (
                "the_table_lists_every_edge",
                &["view -> winit (normal): in Cargo.toml, not in docs/architecture.md"]
            ),
            (
                "nothing_depends_on_an_adapter",
                &["view -> winit (normal): only launchers in the layers may depend on an adapter"]
            ),
        ])
    );
}

// A layered crate's dev-dependency on an adapter is reported.
#[test]
fn a_dev_edge_to_an_adapter_is_reported() {
    let problems = Fixture::new()
        .package("view", |package| package.depends("dev", &["vello"]))
        .problems();

    assert_eq!(
        problems,
        fired(&[
            (
                "the_table_lists_every_edge",
                &["view -> vello (dev): in Cargo.toml, not in docs/architecture.md"]
            ),
            (
                "nothing_depends_on_an_adapter",
                &["view -> vello (dev): only launchers in the layers may depend on an adapter"]
            ),
        ])
    );
}

// The facade's required dependency on a seam's crate is reported.
#[test]
fn the_facade_reports_a_required_seam_crate() {
    let problems = Fixture::new()
        .package("artic", |package| package.depends("normal", &["lang"]))
        .problems();

    assert_eq!(
        problems,
        fired(&[
            (
                "the_table_lists_every_edge",
                &[
                    "artic -> lang (normal): not optional in Cargo.toml, yet the table puts it behind `ui`"
                ]
            ),
            (
                "the_facade_adds_no_seam_by_default",
                &["artic -> lang: a seam's crate, so it comes with a feature"]
            ),
        ])
    );
}

// A default feature that adds a seam's crate with `dep:` is reported.
#[test]
fn the_facade_reports_a_default_feature_adding_a_seam_crate() {
    let problems = Fixture::new()
        .package("artic", |package| {
            package.feature("default", &["std", "dep:lang"])
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "the_facade_adds_no_seam_by_default",
            &["artic's default features add lang, a seam's crate"]
        )])
    );
}

// A feature the default features nest, which adds a seam's crate, is reported.
#[test]
fn the_facade_reports_a_nested_feature_adding_a_seam_crate() {
    let problems = Fixture::new()
        .package("artic", |package| {
            package.feature("std", &["view/std", "lang?/std", "ui"])
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "the_facade_adds_no_seam_by_default",
            &["artic's default features add lang, a seam's crate"]
        )])
    );
}

// A default feature that turns on a seam crate's feature with `x/f`, which adds the crate, is
// reported; the base's `x?/f` doesn't add it.
#[test]
fn the_facade_reports_a_crate_feature_adding_a_seam_crate() {
    let problems = Fixture::new()
        .package("artic", |package| {
            package.feature("std", &["view/std", "lang/std"])
        })
        .problems();

    assert_eq!(
        problems,
        fired(&[(
            "the_facade_adds_no_seam_by_default",
            &["artic's default features add lang, a seam's crate"]
        )])
    );
}

// A README layer that differs from docs/architecture.md's fails.
#[test]
#[should_panic(expected = "README.md's crates and layers differ from docs/architecture.md's")]
fn readme_layers_match_fails_on_another_layer() {
    let readme = edited(FIXTURE_README, "| 3 | `artic` |", "| 2 | `artic` |");
    rules::readme_layers_match(&Architecture::parse(FIXTURE_ARCHITECTURE), &readme);
}

// A crate the README lists twice fails.
#[test]
#[should_panic(expected = "README.md lists a crate twice")]
fn readme_layers_match_fails_on_a_crate_listed_twice() {
    let readme = edited(
        FIXTURE_README,
        "| 3 | `artic` |",
        "| 2 | `view` | Again |\n| 3 | `artic` |",
    );
    rules::readme_layers_match(&Architecture::parse(FIXTURE_ARCHITECTURE), &readme);
}

// Two Seams rows for one seam fail.
#[test]
#[should_panic(expected = "the Seams table has two Host rows")]
fn parse_fails_on_two_seams_rows() {
    Architecture::parse(&edited(
        FIXTURE_ARCHITECTURE,
        "| Host | `Host` | `winit` |",
        "| Host | `Host` | `winit` |\n| Host | `Host` | `vello` |",
    ));
}

// A crate in two Layers rows fails.
#[test]
#[should_panic(expected = "core is in two Layers rows")]
fn parse_fails_on_two_layers_rows() {
    Architecture::parse(&edited(
        FIXTURE_ARCHITECTURE,
        "| 3 | `artic` |",
        "| 3 | `artic`, `core` |",
    ));
}

// A layer that is neither a number nor `outside` fails.
#[test]
#[should_panic(expected = "layer `three` isn't a number or `outside`")]
fn parse_fails_on_a_bad_layer() {
    Architecture::parse(&edited(
        FIXTURE_ARCHITECTURE,
        "| 3 | `artic` |",
        "| three | `artic` |",
    ));
}

// A dependency cell with prose fails, naming its crate.
#[test]
#[should_panic(expected = "view: ``ident` (soon)` isn't a crate in backticks")]
fn parse_fails_on_a_bad_cell() {
    Architecture::parse(&edited(
        FIXTURE_ARCHITECTURE,
        "`ident` (planned)",
        "`ident` (soon)",
    ));
}

// A document without one of the five tables fails.
#[test]
#[should_panic(
    expected = "docs/architecture.md has no table headed | Crate | Dev-depends on | Why |"
)]
fn parse_fails_on_a_missing_table() {
    Architecture::parse(&edited(
        FIXTURE_ARCHITECTURE,
        "| Crate | Dev-depends on | Why |",
        "| Crate | Dev-dependents | Why |",
    ));
}

// Two dependency rows for one crate are reported once, not once per column.
#[test]
fn parse_reports_two_dependency_rows_once() {
    let document = edited(
        FIXTURE_ARCHITECTURE,
        "| `ident` | none | none |",
        "| `ident` | none | none |\n| `ident` | none | none |",
    );

    assert_eq!(
        panic_message(|| {
            Architecture::parse(&document);
        }),
        Some("ident has two dependency rows".to_owned())
    );
}

// `packages` keeps workspace dependencies, build ones as normal, drops the package itself and
// outside crates, and reads `publish` unset or naming a registry as publishable.
#[test]
fn packages_read_cargo_metadata() {
    let json = serde_json::json!({
        "packages": [
            {
                "name": "a",
                "publish": null,
                "features": { "x": ["dep:b"] },
                "dependencies": [
                    { "name": "b", "kind": null, "optional": true },
                    { "name": "c", "kind": "dev", "optional": false },
                    { "name": "c", "kind": "build", "optional": false },
                    { "name": "a", "kind": "dev", "optional": false },
                    { "name": "serde", "kind": null, "optional": false }
                ]
            },
            { "name": "b", "publish": [], "features": {}, "dependencies": [] },
            { "name": "c", "publish": ["crates-io"], "features": {}, "dependencies": [] }
        ]
    });

    assert_eq!(
        packages(&json),
        BTreeMap::from([
            (
                "a".to_owned(),
                package()
                    .optional("b")
                    .depends("normal", &["c"])
                    .depends("dev", &["c"])
                    .feature("x", &["dep:b"]),
            ),
            ("b".to_owned(), package().unpublished()),
            ("c".to_owned(), package()),
        ])
    );
}
