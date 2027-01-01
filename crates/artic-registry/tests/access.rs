// `PropertyInfo::access` and `AttachedPropertyInfo::access`: with the `access` feature, each
// derived property and attached property carries the thunks a runtime loader writes it through;
// without it, none carries any, so an app without a loader keeps none. The same holds for the
// `TypeInfo::from_view` and `TypeInfo::rebind_view` a code type's thunks fill. A static item's
// getter is also present only with the feature. CI runs this file both ways.

use artic_core::Object;
use artic_core::property::{Property, PropertyVisitor};
use artic_core::tree::{Handle, NodeId, UiTree};
use artic_macros::{UiType, ui_static};
use artic_registry::{FromView, RebindView, Registry, StaticInfo, UiType, ViewError};

#[ui_static(expose)]
pub const SPAN: f32 = 12.0;

/// Looks up the exposed item by the path its defining crate registers.
fn registered_span() -> &'static StaticInfo {
    Registry::from_link_time()
        .expect("no duplicate types or items")
        .static_by_rust_path("access::SPAN")
        .expect("access::SPAN is registered and exposed")
}

// Without access, the item remains visible but has no getter.
#[cfg(not(feature = "access"))]
#[test]
fn static_item_has_no_getter_without_access() {
    assert!(registered_span().getter::<f32>().is_none());
}

// With access, the getter returns the exposed item's value.
#[cfg(feature = "access")]
#[test]
fn static_item_getter_returns_the_value_with_access() {
    let getter = registered_span()
        .getter::<f32>()
        .expect("access supplies the f32 getter");
    assert_eq!(getter(), 12.0);
}

#[derive(Debug, Clone, PartialEq, Default, UiType)]
#[ui(value)]
struct Needle {
    #[ui]
    length: f32,
}

#[derive(Debug, UiType)]
#[ui(attached(name = "Slot", ty = usize, target = any))]
struct Gauge {
    #[ui]
    width: Property<f32>,
    #[ui]
    label: Property<Option<String>>,
    #[ui(content)]
    child: Property<Option<NodeId>>,
}

// Without the feature, no property of a type or of a value type has thunks, nor does an attached
// property.
#[cfg(not(feature = "access"))]
#[test]
fn no_property_has_access_without_the_feature() {
    let properties = Gauge::TYPE_INFO
        .properties
        .iter()
        .chain(Needle::TYPE_INFO.properties);

    for info in properties {
        assert!(info.access.is_none(), "{} has thunks", info.name);
    }
    for info in Gauge::TYPE_INFO.attached_properties {
        assert!(info.access.is_none(), "{} has thunks", info.name);
    }
}

// With the feature, every property of a type and of a value type has its thunks, and so does
// every attached property.
#[cfg(feature = "access")]
#[test]
fn every_property_has_access_with_the_feature() {
    let properties = Gauge::TYPE_INFO
        .properties
        .iter()
        .chain(Needle::TYPE_INFO.properties);

    for info in properties {
        assert!(info.access.is_some(), "{} has no thunks", info.name);
    }
    for info in Gauge::TYPE_INFO.attached_properties {
        assert!(info.access.is_some(), "{} has no thunks", info.name);
    }
}

/// A code type and its view's named nodes, as a compiled view and `#[ui_class]` write them.
#[cfg_attr(
    not(feature = "access"),
    expect(dead_code, reason = "only the access feature's thunk builds it")
)]
mod shelf {
    use super::*;

    /// The named nodes of a code type's view, filled as a compiled view fills them.
    #[derive(Debug, Clone, Copy)]
    pub(super) struct ShelfView {
        pub(super) gauge: Handle<Gauge>,
    }

    impl ShelfView {
        pub(super) fn from_nodes(
            tree: &UiTree,
            lookup: &dyn Fn(&str) -> Option<NodeId>,
        ) -> Result<ShelfView, Vec<ViewError>> {
            let node =
                lookup("gauge").ok_or_else(|| vec![ViewError::Missing { field: "gauge" }])?;
            let gauge = tree.handle(node).ok_or_else(|| {
                vec![ViewError::WrongType {
                    field: "gauge",
                    expected: "Gauge",
                }]
            })?;
            Ok(ShelfView { gauge })
        }
    }

    /// A code type built from its view's named nodes.
    #[derive(Debug)]
    pub(super) struct Shelf {
        pub(super) ui: ShelfView,
    }

    impl Shelf {
        pub(super) fn new(ui: ShelfView) -> Shelf {
            Shelf { ui }
        }
    }

    impl Object for Shelf {
        fn visit_properties(&self, _visitor: &mut PropertyVisitor<'_>) {}
    }
}

static SHELF_FROM_VIEW: Option<FromView> =
    artic_registry::__private::from_view!(shelf::ShelfView, shelf::Shelf);

// Without the feature, a code type keeps no thunk that builds it from its view.
#[cfg(not(feature = "access"))]
#[test]
fn no_code_type_has_from_view_without_the_feature() {
    assert!(SHELF_FROM_VIEW.is_none());
}

// With the feature, a code type's thunk builds it from the nodes its view names, and allocates it.
#[cfg(feature = "access")]
#[test]
fn from_view_builds_the_code_type_from_its_named_nodes() {
    let mut tree = UiTree::new();
    let gauge = (Gauge::TYPE_INFO.new.expect("created from defaults"))(&mut tree);
    let from_view = SHELF_FROM_VIEW.expect("the access feature is on");

    let shelf = from_view(&mut tree, &|field| (field == "gauge").then_some(gauge))
        .expect("every name is found");

    let shelf = tree.get_as::<shelf::Shelf>(shelf).expect("a shelf");
    assert_eq!(shelf.ui.gauge.id(), gauge);
}

// With the feature, a code type's thunk returns its view's errors and allocates nothing.
#[cfg(feature = "access")]
#[test]
fn from_view_returns_the_views_errors() {
    let mut tree = UiTree::new();
    let from_view = SHELF_FROM_VIEW.expect("the access feature is on");

    let errors = from_view(&mut tree, &|_| None).expect_err("no name is found");

    assert_eq!(errors, [ViewError::Missing { field: "gauge" }]);
    assert!(tree.is_empty());
}

static SHELF_REBIND_VIEW: Option<RebindView> =
    artic_registry::__private::rebind_view!(shelf::ShelfView, shelf::Shelf);

// Without the feature, a code type keeps no thunk that points one of its nodes at another's named
// nodes.
#[cfg(not(feature = "access"))]
#[test]
fn no_code_type_has_rebind_view_without_the_feature() {
    assert!(SHELF_REBIND_VIEW.is_none());
}

/// A gauge and a shelf built from it by the access feature's thunk, in `tree`: the gauge's id and
/// the shelf's.
#[cfg(feature = "access")]
fn shelf_of_a_gauge(tree: &mut UiTree) -> (NodeId, NodeId) {
    let gauge = (Gauge::TYPE_INFO.new.expect("created from defaults"))(tree);
    let from_view = SHELF_FROM_VIEW.expect("the access feature is on");
    let shelf =
        from_view(tree, &|field| (field == "gauge").then_some(gauge)).expect("every name is found");
    (gauge, shelf)
}

/// The gauge the shelf `shelf` names.
#[cfg(feature = "access")]
fn gauge_of(tree: &UiTree, shelf: NodeId) -> NodeId {
    tree.get_as::<shelf::Shelf>(shelf)
        .expect("a shelf")
        .ui
        .gauge
        .id()
}

// With the feature, a code type's thunk points one node of the type at the named nodes of another,
// which it leaves as it was.
#[cfg(feature = "access")]
#[test]
fn rebind_view_points_the_kept_node_at_the_fresh_ones_named_nodes() {
    let mut tree = UiTree::new();
    let (_, kept) = shelf_of_a_gauge(&mut tree);
    let (gauge, fresh) = shelf_of_a_gauge(&mut tree);
    let rebind_view = SHELF_REBIND_VIEW.expect("the access feature is on");

    assert!(rebind_view(&mut tree, fresh, kept));

    assert_eq!(gauge_of(&tree, kept), gauge);
    assert_eq!(gauge_of(&tree, fresh), gauge);
}

// With the feature, a code type's thunk refuses a node of another type, or one the tree no longer
// holds, on either side, and changes nothing.
#[cfg(feature = "access")]
#[test]
fn rebind_view_refuses_a_node_of_another_type_or_a_stale_one() {
    let mut tree = UiTree::new();
    let (gauge, kept) = shelf_of_a_gauge(&mut tree);
    let (_, fresh) = shelf_of_a_gauge(&mut tree);
    let (_, stale) = shelf_of_a_gauge(&mut tree);
    tree.free(stale);
    let rebind_view = SHELF_REBIND_VIEW.expect("the access feature is on");

    for (from, into) in [(gauge, kept), (fresh, gauge), (stale, kept), (fresh, stale)] {
        assert!(
            !rebind_view(&mut tree, from, into),
            "{from:?} into {into:?}"
        );
    }

    assert_eq!(gauge_of(&tree, kept), gauge);
}
