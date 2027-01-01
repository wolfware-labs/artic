mod error;

use crate::{AttachedPropertyInfo, StaticInfo, TypeInfo, UI_STATICS, UI_TYPES};
pub use error::{Duplicate, RegistryError};
use std::collections::{HashMap, HashSet};

/// What a lookup by namespace and name found.
#[derive(Debug, Clone)]
pub enum Lookup {
    /// The one type with that name in the namespace.
    Found(&'static TypeInfo),
    /// Several types share the name in the namespace; their Rust paths tell them apart.
    Ambiguous(Vec<&'static TypeInfo>),
    /// No type has that name in the namespace.
    Missing,
}

impl Lookup {
    /// The type, if exactly one was found.
    #[must_use]
    pub fn found(self) -> Option<&'static TypeInfo> {
        match self {
            Lookup::Found(info) => Some(info),
            Lookup::Ambiguous(_) | Lookup::Missing => None,
        }
    }
}

/// Which registered items a caller may name.
#[derive(Debug, Default, Clone, Copy, Eq, PartialEq)]
pub enum StaticReach {
    /// Only items their authors exposed to runtime files.
    #[default]
    Exposed,
    /// All registered items, for compilation and development tools.
    Every,
}

/// The descriptor slices that [`Registry::from_entries`] indexes.
///
/// Each new descriptor kind adds a field. Use `..Default::default()` to leave other slices empty.
#[derive(Debug, Default)]
pub struct Entries<'a> {
    /// The types available to the view.
    pub types: &'a [&'static TypeInfo],
    /// The registered items, including those hidden from runtime files.
    pub statics: &'a [&'static StaticInfo],
}

/// Lookup tables over [`TypeInfo`] and [`StaticInfo`] descriptors.
///
/// Build it once, usually with [`from_link_time`](Registry::from_link_time), and keep it: every
/// lookup returns a `&'static` descriptor, which stays valid after the registry is dropped.
#[derive(Debug, Default)]
pub struct Registry {
    by_name: HashMap<&'static str, HashMap<&'static str, Vec<&'static TypeInfo>>>,
    by_rust_path: HashMap<&'static str, &'static TypeInfo>,
    statics: HashMap<&'static str, &'static StaticInfo>,
    reach: StaticReach,
    attached: HashMap<&'static str, HashMap<&'static str, &'static AttachedPropertyInfo>>,
}

impl Registry {
    /// Indexes every type and static item in [`UI_TYPES`] and [`UI_STATICS`].
    ///
    /// # Errors
    ///
    /// Returns the duplicates, as [`from_entries`](Registry::from_entries) does.
    pub fn from_link_time() -> Result<Registry, RegistryError> {
        Self::from_entries(Entries {
            types: &UI_TYPES,
            statics: &UI_STATICS,
        })
    }

    /// Builds a registry over `types`.
    ///
    /// # Errors
    ///
    /// Returns every duplicate at once: two types with the same Rust path, a type with two
    /// properties of one name, or one owner declaring the same attached property twice. Two types
    /// may share a name, even in one crate; a lookup by name then reports them as
    /// [`Ambiguous`](Lookup::Ambiguous).
    pub fn from_types(types: &[&'static TypeInfo]) -> Result<Registry, RegistryError> {
        Self::from_entries(Entries {
            types,
            ..Default::default()
        })
    }

    /// Indexes the supplied entries. Only exposed static items are visible by default.
    ///
    /// # Errors
    ///
    /// Reports every duplicate [`from_types`](Self::from_types) would and every repeated item path.
    pub fn from_entries(entries: Entries<'_>) -> Result<Registry, RegistryError> {
        let mut registry = Registry::default();
        let mut duplicates = Vec::new();
        for info in entries.types {
            registry
                .by_name
                .entry(info.namespace())
                .or_default()
                .entry(info.name)
                .or_default()
                .push(info);
            if registry.by_rust_path.insert(info.rust_path, info).is_some() {
                duplicates.push(Duplicate::RustPath {
                    path: info.rust_path,
                });
            }
            let mut names = HashSet::new();
            let groups = info.groups.iter().flat_map(|group| group.properties);
            for property in info.properties.iter().chain(groups) {
                if !names.insert(property.name) {
                    duplicates.push(Duplicate::Property {
                        owner: info.rust_path,
                        name: property.name,
                    });
                }
            }
            for attached in info.attached_properties {
                let owned = registry.attached.entry(info.rust_path).or_default();
                if owned.insert(attached.name, attached).is_some() {
                    duplicates.push(Duplicate::AttachedProperty {
                        owner: info.rust_path,
                        name: attached.name,
                    });
                }
            }
        }
        for item in entries.statics {
            if registry.statics.insert(item.rust_path, item).is_some() {
                duplicates.push(Duplicate::StaticPath {
                    path: item.rust_path,
                });
            }
        }
        for types in registry.by_name.values_mut().flat_map(HashMap::values_mut) {
            types.sort_by_key(|info| info.rust_path);
        }
        if duplicates.is_empty() {
            Ok(registry)
        } else {
            duplicates.sort();
            Err(RegistryError { duplicates })
        }
    }

    /// Looks up the type named `name` in `namespace`, a crate such as `artic_controls`. Names are
    /// exact and case-sensitive. Two types of one name in one crate make the name
    /// [`Ambiguous`](Lookup::Ambiguous); [`type_by_rust_path`](Registry::type_by_rust_path) finds
    /// each.
    #[must_use]
    pub fn type_by_name(&self, namespace: &str, name: &str) -> Lookup {
        match self
            .by_name
            .get(namespace)
            .and_then(|names| names.get(name))
            .map(Vec::as_slice)
        {
            None | Some([]) => Lookup::Missing,
            Some([one]) => Lookup::Found(one),
            Some(many) => Lookup::Ambiguous(many.to_vec()),
        }
    }

    /// Returns the type whose full Rust path is `path`, such as `my_app::views::Gauge`.
    #[must_use]
    pub fn type_by_rust_path(&self, path: &str) -> Option<&'static TypeInfo> {
        self.by_rust_path.get(path).copied()
    }

    /// Sets which static items a lookup may return.
    #[must_use]
    pub fn with_static_reach(mut self, reach: StaticReach) -> Self {
        self.reach = reach;
        self
    }

    /// Looks up a visible static item by its exact defining path.
    #[must_use]
    pub fn static_by_rust_path(&self, path: &str) -> Option<&'static StaticInfo> {
        self.statics
            .get(path)
            .copied()
            .filter(|item| item.exposed || self.reach == StaticReach::Every)
    }

    /// Returns the attached property `name` declared by `owner`, such as `Row` on `Grid`.
    #[must_use]
    pub fn attached_property(
        &self,
        owner: &TypeInfo,
        name: &str,
    ) -> Option<&'static AttachedPropertyInfo> {
        self.attached.get(owner.rust_path)?.get(name).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collection::tests::Leaf;
    use crate::{AttachedTarget, PropertyGroupInfo, PropertyInfo};
    use artic_core::property::Affects;
    use artic_core::tree::{NodeId, UiTree};
    use pretty_assertions::assert_eq;

    fn new_node(tree: &mut UiTree) -> NodeId {
        tree.alloc(Box::new(Leaf))
    }

    /// Returns a descriptor with no properties, events or attached properties.
    const fn info(name: &'static str, rust_path: &'static str) -> TypeInfo {
        TypeInfo::node(name, rust_path, crate::is_a::<Leaf>).with_new(new_node)
    }

    static GROUP: [PropertyInfo; 1] =
        [PropertyInfo::new("Margin", "margin", "Thickness").with_affects(Affects::LAYOUT)];
    static GROUPS: [PropertyGroupInfo; 1] = [PropertyGroupInfo {
        field: "layout",
        properties: &GROUP,
        methods: "artic_element::LayoutMethods",
    }];

    // A type's properties include its groups', each with the field of the group it lives in.
    #[test]
    fn property_lookup_searches_groups() {
        let info = info("Border", "artic_controls::Border").with_groups(&GROUPS);

        let found = info.property("Margin").expect("Margin, from the group");
        assert_eq!(found.group, Some("layout"));
        assert!(info.property("Padding").is_none());
    }

    // A type's own property named like a group's is a duplicate.
    #[test]
    fn own_property_shadowing_a_group_is_a_duplicate() {
        static OWN: [PropertyInfo; 1] = [PropertyInfo::new("Margin", "margin", "f32")];
        static BORDER: TypeInfo = info("Border", "artic_controls::Border")
            .with_properties(&OWN)
            .with_groups(&GROUPS);

        let error = Registry::from_types(&[&BORDER]).unwrap_err();
        assert_eq!(
            error.duplicates,
            [Duplicate::Property {
                owner: BORDER.rust_path,
                name: "Margin",
            }]
        );
    }

    static BUTTON: TypeInfo = info("Button", "artic_controls::Button");
    static GAUGE: TypeInfo = info("Gauge", "app::views::Gauge");
    static GRID: TypeInfo = info("Grid", "artic_controls::Grid").with_attached_properties(&[
        AttachedPropertyInfo::new("Row", "usize", AttachedTarget::ChildrenOfOwner),
    ]);

    static HOME_PAGE: TypeInfo = info("Page", "my_app::home::Page");
    static SETTINGS_PAGE: TypeInfo = info("Page", "my_app::settings::Page");

    static SHARED: StaticInfo =
        StaticInfo::new("app::views::Gauge", "f32", std::any::TypeId::of::<f32>).with_exposed();
    static LOCAL: StaticInfo = StaticInfo::new("app::LOCAL", "i32", std::any::TypeId::of::<i32>);

    // Separate indexes let a type and an item share the same exact Rust path.
    #[test]
    fn static_lookup_uses_the_whole_path_and_case() {
        let registry = Registry::from_entries(Entries {
            types: &[&GAUGE],
            statics: &[&SHARED, &LOCAL],
        })
        .unwrap();

        assert!(std::ptr::eq(
            registry.type_by_rust_path(GAUGE.rust_path).unwrap(),
            &GAUGE
        ));
        assert!(std::ptr::eq(
            registry.static_by_rust_path(GAUGE.rust_path).unwrap(),
            &SHARED
        ));
        for path in ["app::views::gauge", "app::views", "app::LOCAL"] {
            assert!(registry.static_by_rust_path(path).is_none(), "{path}");
        }
        let all = registry.with_static_reach(StaticReach::Every);
        assert!(std::ptr::eq(
            all.static_by_rust_path(LOCAL.rust_path).unwrap(),
            &LOCAL
        ));
        assert!(std::ptr::eq(
            all.static_by_rust_path(SHARED.rust_path).unwrap(),
            &SHARED
        ));
    }

    // Every constructor limits lookup to exposed items until the caller widens the reach.
    #[test]
    fn the_default_reach_is_exposed() {
        for mut registry in [
            Registry::default(),
            Registry::from_types(&[&GAUGE]).unwrap(),
            Registry::from_entries(Entries::default()).unwrap(),
            Registry::from_link_time().unwrap(),
        ] {
            assert_eq!(registry.reach, StaticReach::Exposed);
            registry.statics.insert(LOCAL.rust_path, &LOCAL);
            registry.statics.insert(SHARED.rust_path, &SHARED);
            assert!(registry.static_by_rust_path(LOCAL.rust_path).is_none());
            assert!(registry.static_by_rust_path(SHARED.rust_path).is_some());
        }
    }

    // A types-only registry indexes its types and has no items.
    #[test]
    fn from_types_uses_no_statics() {
        for registry in [
            Registry::from_types(&[&GAUGE]).unwrap(),
            Registry::from_entries(Entries {
                types: &[&GAUGE],
                ..Default::default()
            })
            .unwrap(),
        ] {
            assert!(registry.type_by_rust_path(GAUGE.rust_path).is_some());
            assert!(registry.static_by_rust_path(SHARED.rust_path).is_none());
        }
    }

    // Duplicate item paths sort with duplicate type paths regardless of registration order.
    #[test]
    fn duplicate_statics_are_sorted_with_the_other_duplicates() {
        for items in [
            [&SHARED, &SHARED, &LOCAL, &LOCAL],
            [&LOCAL, &LOCAL, &SHARED, &SHARED],
        ] {
            let error = Registry::from_entries(Entries {
                types: &[&GAUGE, &GAUGE],
                statics: &items,
            })
            .unwrap_err();
            assert_eq!(
                error.duplicates,
                [
                    Duplicate::RustPath {
                        path: GAUGE.rust_path
                    },
                    Duplicate::StaticPath {
                        path: LOCAL.rust_path
                    },
                    Duplicate::StaticPath {
                        path: SHARED.rust_path
                    },
                ]
            );
        }
    }

    // The getter can only be recovered with its original return type.
    #[test]
    fn static_getter_checks_its_return_type() {
        static GET: fn() -> f32 = || 42.0;
        let item = StaticInfo::new("app::WIDTH", "f32", std::any::TypeId::of::<f32>);
        assert!(item.getter::<f32>().is_none());
        let item = item.with_getter(&GET);

        assert_eq!(item.getter::<f32>().unwrap()(), 42.0);
        assert!(item.getter::<i32>().is_none());
    }

    // A type's namespace is the first segment of its Rust path: its crate.
    #[test]
    fn namespace_is_the_first_segment_of_the_rust_path() {
        assert_eq!(
            info("Border", "artic_controls::border::Border").namespace(),
            "artic_controls"
        );
    }

    // A path without segments is its own namespace.
    #[test]
    fn namespace_of_a_path_without_segments_is_the_path() {
        assert_eq!(info("Dial", "Dial").namespace(), "Dial");
    }

    // Two types of one name in one crate are both registered: the name is ambiguous, and each Rust
    // path finds its own.
    #[test]
    fn same_name_in_one_crate_is_ambiguous_by_name_and_found_by_path() {
        let registry =
            Registry::from_types(&[&HOME_PAGE, &SETTINGS_PAGE]).expect("not a duplicate");

        match registry.type_by_name("my_app", "Page") {
            Lookup::Ambiguous(found) => assert_eq!(found.len(), 2),
            other => panic!("expected ambiguity, got {other:?}"),
        }
        assert!(std::ptr::eq(
            registry.type_by_rust_path("my_app::home::Page").unwrap(),
            &HOME_PAGE
        ));
        assert!(std::ptr::eq(
            registry
                .type_by_rust_path("my_app::settings::Page")
                .unwrap(),
            &SETTINGS_PAGE
        ));
    }

    // An ambiguous name lists its types sorted by Rust path, whatever order they came in, so a
    // report reads the same in every build.
    #[test]
    fn ambiguous_types_are_sorted_by_rust_path() {
        let forward = Registry::from_types(&[&HOME_PAGE, &SETTINGS_PAGE]).expect("not a duplicate");
        let backward =
            Registry::from_types(&[&SETTINGS_PAGE, &HOME_PAGE]).expect("not a duplicate");

        for registry in [forward, backward] {
            let Lookup::Ambiguous(found) = registry.type_by_name("my_app", "Page") else {
                panic!("expected ambiguity");
            };
            let paths = found.iter().map(|info| info.rust_path).collect::<Vec<_>>();
            assert_eq!(paths, ["my_app::home::Page", "my_app::settings::Page"]);
        }
    }

    // The same Rust path registered twice is still an error.
    #[test]
    fn same_rust_path_twice_is_an_error() {
        assert_eq!(
            Registry::from_types(&[&HOME_PAGE, &HOME_PAGE])
                .unwrap_err()
                .duplicates,
            [Duplicate::RustPath {
                path: "my_app::home::Page"
            }]
        );
    }

    // A name nothing registered is missing; a found one is found.
    #[test]
    fn missing_name_is_missing() {
        let registry = Registry::from_types(&[&HOME_PAGE]).expect("no duplicates");

        assert!(matches!(
            registry.type_by_name("my_app", "Gone"),
            Lookup::Missing
        ));
        assert!(matches!(
            registry.type_by_name("other", "Page"),
            Lookup::Missing
        ));
        assert!(registry.type_by_name("my_app", "Page").found().is_some());
    }

    // A name is found in its namespace exactly as written; another case or another namespace finds
    // nothing.
    #[test]
    fn lookup_is_exact_and_case_sensitive() {
        let registry = Registry::from_types(&[&BUTTON]).expect("no duplicates");

        assert_eq!(
            registry
                .type_by_name("artic_controls", "Button")
                .found()
                .map(|info| info.rust_path),
            Some("artic_controls::Button")
        );
        assert!(matches!(
            registry.type_by_name("artic_controls", "button"),
            Lookup::Missing
        ));
        assert!(matches!(
            registry.type_by_name("app", "Button"),
            Lookup::Missing
        ));
    }

    // A type is found by its full Rust path, which is how `using:` prefixes resolve.
    #[test]
    fn lookup_by_rust_path() {
        let registry = Registry::from_types(&[&BUTTON, &GAUGE]).expect("no duplicates");

        assert_eq!(
            registry
                .type_by_rust_path("app::views::Gauge")
                .map(|info| info.name),
            Some("Gauge")
        );
        assert!(registry.type_by_rust_path("app::views::Missing").is_none());
    }

    // An attached property is found through the type that owns it, not through other types.
    #[test]
    fn attached_property_lookup_by_owner() {
        let registry = Registry::from_types(&[&BUTTON, &GRID]).expect("no duplicates");

        assert_eq!(
            registry
                .attached_property(&GRID, "Row")
                .map(|row| row.value_type),
            Some("usize")
        );
        assert!(registry.attached_property(&BUTTON, "Row").is_none());
        assert!(registry.attached_property(&GRID, "Column").is_none());
    }

    // Every duplicate is reported at once, sorted, whatever order the types came in.
    #[test]
    fn every_duplicate_is_reported_in_sorted_order() {
        static GRID_AGAIN: TypeInfo = info("Grid", "artic_controls::Grid")
            .with_attached_properties(&[
                AttachedPropertyInfo::new("Row", "usize", AttachedTarget::ChildrenOfOwner),
                AttachedPropertyInfo::new("Row", "usize", AttachedTarget::ChildrenOfOwner),
            ]);

        let forward = Registry::from_types(&[&GRID, &GRID_AGAIN, &BUTTON]).expect_err("duplicates");
        let backward =
            Registry::from_types(&[&BUTTON, &GRID_AGAIN, &GRID]).expect_err("duplicates");

        assert_eq!(forward, backward);
        assert_eq!(
            forward.duplicates,
            [
                Duplicate::RustPath {
                    path: "artic_controls::Grid"
                },
                Duplicate::AttachedProperty {
                    owner: "artic_controls::Grid",
                    name: "Row",
                },
                Duplicate::AttachedProperty {
                    owner: "artic_controls::Grid",
                    name: "Row",
                },
            ]
        );
    }
}
