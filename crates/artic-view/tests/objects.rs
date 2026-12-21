//! Value objects in property elements and in explicit and implicit collections.

#[allow(dead_code, reason = "only the check helper is shared with these tests")]
mod common;

use artic_diagnostics::Diagnostics;
use artic_registry::{ContentInfo, PropertyInfo, TypeInfo, TypeKind};
use artic_view::document::{Document, Element, Member, PropertyValue};
use artic_view::testing::*;
use artic_view::{CheckedContent, CheckedValue, CheckedView};
use common::check;

static DOT: TypeInfo = info("Dot", "test_ui::Dot")
    .with_kind(TypeKind::Value)
    .with_properties(&[PropertyInfo::new("Size", "size", "f32")]);
static POINTS: TypeInfo = points(|| Some(DOTS), None);
/// The points that define a line segment.
static PAIR: TypeInfo = points(|| Some(DOTS), Some(2));
/// A node with room for two dots.
static PLOT: TypeInfo = info("Plot", "test_ui::Plot").with_content(PAIR.content.unwrap());
/// A collection of dots that markup cannot create.
static PRESET: TypeInfo = TypeInfo::node("Preset", "test_ui::Preset", no_object)
    .with_kind(TypeKind::Value)
    .with_content(POINTS.content.unwrap());

/// A collection with the given restriction on its items.
const fn points(
    takes: fn() -> Option<&'static [&'static TypeInfo]>,
    max: Option<usize>,
) -> TypeInfo {
    info("Points", "test_ui::Points")
        .with_kind(TypeKind::Value)
        .with_content(ContentInfo::Collection {
            field: "items",
            method: None,
            max,
            takes,
            convert_items: false,
            text_wrapper: || None,
            add_child,
            add_children,
        })
}

static DOTS: &[&TypeInfo] = &[&DOT];
static SERIES: &[&TypeInfo] = &[&POINTS];
static SEGMENTS: &[&TypeInfo] = &[&PAIR];
static SHAPES: &[&TypeInfo] = &[&DOT, &POINTS];
static PLOTS: &[&TypeInfo] = &[&PLOT];
static PRESETS: &[&TypeInfo] = &[&PRESET];
static GRAPH: TypeInfo = info("Graph", "test_ui::Graph").with_properties(&[
    PropertyInfo::new("Origin", "origin", "Dot").with_objects(|| DOTS),
    PropertyInfo::new("Series", "series", "Points").with_objects(|| SERIES),
    PropertyInfo::new("Segment", "segment", "Points").with_objects(|| SEGMENTS),
    PropertyInfo::new("Shape", "shape", "Shape").with_objects(|| SHAPES),
    PropertyInfo::new("Nodes", "nodes", "Plot").with_objects(|| PLOTS),
    PropertyInfo::new("Fixed", "fixed", "Preset").with_objects(|| PRESETS),
    PropertyInfo::new("Title", "title", "String"),
]);

/// A property element at 10 holding the given elements in order.
fn objects(name: &str, elements: Vec<Element>) -> Member {
    property_elements(file(), name, 10, elements)
}

/// Checks a graph whose only property holds the given elements.
fn graph(name: &str, elements: Vec<Element>) -> (CheckedView, Diagnostics) {
    check(&Document {
        root: element(file(), &GRAPH, 0, vec![objects(name, elements)]),
    })
}

/// A point with no written properties.
fn dot(at: usize) -> Element {
    element(file(), &DOT, at, vec![])
}

// A property takes a single listed value and keeps the value's own properties.
#[test]
fn property_holds_one_checked_object() {
    let value = element(file(), &DOT, 20, vec![property(file(), "Size", 30, "3")]);
    let (view, diagnostics) = graph("Shape", vec![value]);
    assert!(diagnostics.is_empty(), "{diagnostics}");
    assert_eq!(view.root, Some(1));
    assert_eq!(view.elements[0].ty.info.name, "Dot");
    assert_eq!(view.elements[0].properties[0].0.info.name, "Size");
    assert_eq!(view.elements[1].properties[0].1, CheckedValue::Object(0));
}

// One or several items of the sole accepted collection type get a wrapper.
#[test]
fn implicit_collection_keeps_items_in_order() {
    for count in [1, 3] {
        let (view, diagnostics) = graph("Series", (0..count).map(|i| dot(20 + 10 * i)).collect());
        assert!(diagnostics.is_empty(), "{diagnostics}");
        assert_eq!(view.root, Some(count + 1));
        let wrapper = &view.elements[count];
        assert_eq!(wrapper.ty.info.name, "Points");
        assert_eq!(wrapper.ty.span, span(file(), 11, 12));
        assert_eq!(
            wrapper.content,
            CheckedContent::Children((0..count).collect())
        );
        assert_eq!(
            view.elements[count + 1].properties[0].1,
            CheckedValue::Object(count)
        );
        for (index, item) in view.elements[..count].iter().enumerate() {
            assert_eq!(item.ty.span.start, 21 + index * 10);
        }
    }
}

// A node keeps both values in written order, with their own type spans.
#[test]
fn node_collection_takes_its_values_in_order() {
    let items = children(file(), 10, vec![dot(20), dot(30)]);
    let root = element(file(), &PLOT, 0, vec![items]);

    let (view, diagnostics) = check(&Document { root });

    assert!(diagnostics.is_empty(), "{diagnostics}");
    assert_eq!(view.root, Some(2));
    assert_eq!(
        view.elements[2].content,
        CheckedContent::Children(vec![0, 1])
    );
    for (item, start) in view.elements[..2].iter().zip([21, 31]) {
        assert_eq!(item.ty.info.name, "Dot");
        assert_eq!(item.ty.span.start, start);
    }
}

// Only the first excess dot gets a diagnostic and no excess item reaches the loader.
#[test]
fn node_collection_stops_at_the_first_extra_dot() {
    for count in [3, 4] {
        let items = children(file(), 10, (0..count).map(|i| dot(20 + 10 * i)).collect());
        let root = element(file(), &PLOT, 0, vec![items]);

        let (view, diagnostics) = check(&Document { root });

        assert_eq!(
            reported(&diagnostics),
            [at("`Plot` holds more than 2 items", 40)]
        );
        assert_eq!(view.root, Some(2));
        assert_eq!(
            view.elements[2].content,
            CheckedContent::Children(vec![0, 1])
        );
    }
}

// A rejected item does not use up a place in the collection.
#[test]
fn node_collection_counts_only_accepted_dots() {
    let label = element(file(), &LABEL, 30, vec![]);
    let items = children(file(), 10, vec![dot(20), label, dot(40), dot(50)]);
    let root = element(file(), &PLOT, 0, vec![items]);

    let (_, diagnostics) = check(&Document { root });

    assert_eq!(
        reported(&diagnostics),
        [
            at("`Plot` takes `Dot`, not `Label`", 30),
            at("`Plot` holds more than 2 items", 50),
        ]
    );
}

// An implicit wrapper refuses the third dot before staging the first.
#[test]
fn implicit_collection_refuses_the_third_dot() {
    let (view, diagnostics) = graph("Segment", vec![dot(20), dot(30), dot(40)]);

    assert_eq!(
        reported(&diagnostics),
        [at("`Points` holds more than 2 items", 40)]
    );
    assert_eq!(view.elements.len(), 1);
    assert!(view.elements[0].properties.is_empty());
}

// A child node cannot join a collection of dots.
#[test]
fn node_collection_refuses_a_node_item() {
    let label = element(file(), &LABEL, 30, vec![]);
    let items = children(file(), 10, vec![dot(20), label]);
    let root = element(file(), &PLOT, 0, vec![items]);

    let (_, diagnostics) = check(&Document { root });

    assert_eq!(
        reported(&diagnostics),
        [at("`Plot` takes `Dot`, not `Label`", 30)]
    );
}

// A node's collection of values rejects nonblank text at the text itself.
#[test]
fn node_collection_refuses_text() {
    let items = content(file(), 10, vec![text(file(), "bad", 20)]);
    let root = element(file(), &PLOT, 0, vec![items]);

    let (_, diagnostics) = check(&Document { root });

    assert_eq!(
        reported(&diagnostics),
        [at("`Plot` takes no text content", 20)]
    );
}

// A value inside a node's collection cannot have a name.
#[test]
fn node_collection_item_keeps_the_value_rules() {
    let item = element(file(), &DOT, 20, vec![name(file(), "point", 25)]);
    let root = element(file(), &PLOT, 0, vec![children(file(), 10, vec![item])]);

    let (view, diagnostics) = check(&Document { root });

    assert_eq!(
        reported(&diagnostics),
        [at("a name identifies an element, but `Dot` is a value", 25)]
    );
    assert!(view.names.is_empty());
}

// A node collection cannot wrap values in an object property.
#[test]
fn implicit_collection_requires_a_value_type() {
    let (view, diagnostics) = graph("Nodes", vec![dot(20), dot(30)]);
    assert_eq!(
        reported(&diagnostics),
        [at("`Nodes` takes `Plot`, not `Dot`", 20)]
    );
    assert_eq!(view.elements.len(), 1);
}

// A wrapper needs a constructor even when its items have one.
#[test]
fn implicit_collection_requires_a_constructor() {
    let (view, diagnostics) = graph("Fixed", vec![dot(20), dot(30)]);
    assert_eq!(
        reported(&diagnostics),
        [at("`Fixed` takes `Preset`, not `Dot`", 20)]
    );
    assert_eq!(view.elements.len(), 1);
}

// A value at the root cannot declare a code type for the view.
#[test]
fn value_root_has_no_code_type() {
    let root = element(file(), &DOT, 0, vec![code_type(file(), "app::Dot", 5)]);
    let (view, diagnostics) = check(&Document { root });
    assert_eq!(
        reported(&diagnostics),
        [
            at("`Dot` is a value, not an element of the tree", 0),
            at("`Dot` is a value: it has no code type", 5),
        ]
    );
    assert!(view.code_type.is_none());
}

// An explicit collection receives its own items once.
#[test]
fn explicit_collection_uses_its_own_content() {
    let collection = element(
        file(),
        &POINTS,
        20,
        vec![children(file(), 30, vec![dot(31), dot(41)])],
    );
    let (view, diagnostics) = graph("Series", vec![collection]);
    assert!(diagnostics.is_empty(), "{diagnostics}");
    assert_eq!(view.root, Some(3));
    assert_eq!(view.elements[2].ty.span.start, 21);
    assert_eq!(
        view.elements[2].content,
        CheckedContent::Children(vec![0, 1])
    );
    assert_eq!(view.elements[3].properties[0].1, CheckedValue::Object(2));
}

// An element in a text property is refused at the element.
#[test]
fn scalar_property_refuses_an_element() {
    let (_, diagnostics) = graph("Title", vec![dot(20)]);
    assert_eq!(
        reported(&diagnostics),
        [at("`Title` is set from text, not an element", 20)]
    );
}

// A node cannot be used as an object, even when several value types are valid.
#[test]
fn object_property_lists_the_accepted_types() {
    let (_, diagnostics) = graph("Shape", vec![element(file(), &LABEL, 20, vec![])]);
    assert_eq!(
        reported(&diagnostics),
        [at("`Shape` takes `Dot` or `Points`, not `Label`", 20)]
    );
}

// A wrong item in an implicit collection is refused at the item.
#[test]
fn implicit_collection_refuses_the_first_wrong_item() {
    let (view, diagnostics) = graph(
        "Series",
        vec![dot(20), element(file(), &LABEL, 30, vec![]), dot(40)],
    );
    assert_eq!(
        reported(&diagnostics),
        [at("`Series` takes `Points`, not `Label`", 30)]
    );
    assert_eq!(view.elements.len(), 1);
}

// A direct collection mixed with its items is not itself an item.
#[test]
fn implicit_collection_refuses_a_direct_value_among_items() {
    let direct = element(file(), &POINTS, 30, vec![]);
    let (_, diagnostics) = graph("Series", vec![dot(20), direct]);
    assert_eq!(
        reported(&diagnostics),
        [at("`Points` takes `Dot`, not `Points`", 30)]
    );
}

// A direct collection does not hide an unresolved item that follows it.
#[test]
fn implicit_collection_reports_an_unknown_type_after_a_direct_value() {
    let direct = element(file(), &POINTS, 20, vec![]);
    let (_, diagnostics) = graph("Series", vec![direct, unknown(file(), 30, vec![])]);
    assert_eq!(reported(&diagnostics), [at("no type `Gauge`", 31)]);
}

// The first direct value in a mixed list gets the collection's item error.
#[test]
fn implicit_collection_reports_the_first_direct_value() {
    let (_, diagnostics) = graph(
        "Series",
        vec![
            dot(20),
            element(file(), &POINTS, 30, vec![]),
            element(file(), &POINTS, 40, vec![]),
        ],
    );
    assert_eq!(
        reported(&diagnostics),
        [at("`Points` takes `Dot`, not `Points`", 30)]
    );
}

// The first element that fits neither the collection nor the property gets the error.
#[test]
fn implicit_collection_reports_the_first_unaccepted_element() {
    let (_, diagnostics) = graph(
        "Series",
        vec![
            dot(20),
            element(file(), &LABEL, 30, vec![]),
            element(file(), &LABEL, 40, vec![]),
        ],
    );
    assert_eq!(
        reported(&diagnostics),
        [at("`Series` takes `Points`, not `Label`", 30)]
    );
}

// An explicit collection can refuse another kind of value.
#[test]
fn explicit_collection_checks_each_item() {
    let invalid = element(file(), &POINTS, 40, vec![]);
    let collection = element(
        file(),
        &POINTS,
        20,
        vec![children(file(), 30, vec![dot(31), invalid])],
    );
    let (_, diagnostics) = graph("Series", vec![collection]);
    assert_eq!(
        reported(&diagnostics),
        [at("`Points` takes `Dot`, not `Points`", 40)]
    );
}

// A property element cannot replace an assignment already written as an attribute.
#[test]
fn attribute_and_object_set_the_same_property_twice() {
    let root = element(
        file(),
        &GRAPH,
        0,
        vec![
            property(file(), "Shape", 5, "text"),
            objects("Shape", vec![dot(20)]),
        ],
    );
    let (view, diagnostics) = check(&Document { root });
    assert_eq!(reported(&diagnostics), [at("`Shape` is set twice", 11)]);
    assert_eq!(diagnostics.iter().next().unwrap().labels[0].span.start, 6);
    assert_eq!(view.elements.len(), 1);
}

// A collection's items go in its content, without a property element for its content field.
#[test]
fn value_content_property_element_is_refused() {
    let collection = element(file(), &POINTS, 20, vec![objects("Items", vec![dot(30)])]);
    let (_, diagnostics) = graph("Series", vec![collection]);
    assert_eq!(
        reported(&diagnostics),
        [at(
            "`Items` is `Points`'s content: write its items inside the element",
            10
        )]
    );
}

// An attached property accepts only scalar values.
#[test]
fn attached_property_refuses_an_object() {
    let mut member = attached(file(), &OPTIONS, "Limit", 10, "2");
    let Member::Attached { value, .. } = &mut member else {
        panic!("expected an attached property")
    };
    *value = Ok(PropertyValue::Elements {
        elements: vec![dot(20)],
        span: span(file(), 15, 21),
    });
    let (_, diagnostics) = check(&Document {
        root: element(file(), &GRAPH, 0, vec![member]),
    });
    assert_eq!(
        reported(&diagnostics),
        [at("`Options.Limit` is set from text, not an element", 20)]
    );
}

// A second direct object points back to the first one.
#[test]
fn direct_objects_are_not_an_implicit_collection() {
    let (_, diagnostics) = graph("Shape", vec![dot(20), dot(30)]);
    assert_eq!(reported(&diagnostics), [at("`Shape` takes one value", 30)]);
    assert_eq!(diagnostics.iter().next().unwrap().labels[0].span.start, 20);
}

// Two explicit collections cannot substitute for one collection of points.
#[test]
fn repeated_wrappers_are_two_direct_values() {
    let first = element(file(), &POINTS, 20, vec![]);
    let second = element(file(), &POINTS, 30, vec![]);
    let (_, diagnostics) = graph("Series", vec![first, second]);
    assert_eq!(reported(&diagnostics), [at("`Series` takes one value", 30)]);
}

// A name, code type and field visibility cannot create fields for values.
#[test]
fn values_have_no_names_or_code_types() {
    for (member, message) in [
        (
            name(file(), "point", 25),
            "a name identifies an element, but `Dot` is a value",
        ),
        (
            code_type(file(), "app::Dot", 25),
            "`Dot` is a value: it has no code type",
        ),
        (
            visibility(file(), "pub", 25),
            "`Dot` is a value: it has no field",
        ),
    ] {
        let (view, diagnostics) = graph("Origin", vec![element(file(), &DOT, 20, vec![member])]);
        assert_eq!(reported(&diagnostics), [at(message, 25)]);
        assert!(view.names.is_empty());
        assert!(view.code_type.is_none());
    }
}

// An attached value would disappear when the staged object leaves the tree.
#[test]
fn staged_values_have_no_attached_properties() {
    let member = attached(file(), &OPTIONS, "Limit", 25, "2");
    let (_, diagnostics) = graph("Origin", vec![element(file(), &DOT, 20, vec![member])]);
    assert_eq!(
        reported(&diagnostics),
        [at("`Dot` is a value: it has no attached properties", 25)]
    );
}

// The language's own type lookup error is reported once.
#[test]
fn missing_object_type_keeps_its_own_error() {
    let (_, diagnostics) = graph("Series", vec![unknown(file(), 20, vec![])]);
    assert_eq!(reported(&diagnostics), [at("no type `Gauge`", 21)]);
}

// A collection of values ignores blank text and rejects nonblank text.
#[test]
fn value_collection_is_not_text() {
    let nodes = vec![text(file(), "", 31), text(file(), "bad", 40)];
    let collection = element(file(), &POINTS, 20, vec![content(file(), 30, nodes)]);
    let (_, diagnostics) = graph("Series", vec![collection]);
    assert_eq!(
        reported(&diagnostics),
        [at("`Points` takes no text content", 40)]
    );
}

// A malformed front end cannot invent an object by handing over an empty list.
#[test]
fn empty_element_list_is_not_an_object() {
    let (_, diagnostics) = graph("Series", vec![]);
    assert_eq!(reported(&diagnostics), [at("`Series` needs a value", 11)]);
}

// A collection with no restriction on its items still requires values, and an empty list
// of accepted types admits nothing.
#[test]
fn explicit_collection_cannot_admit_nodes() {
    static ANY: TypeInfo = points(|| None, None);
    static EMPTY: TypeInfo = points(|| Some(&[]), None);
    for (ty, expected) in [
        (&ANY, "`Points` takes values, not `Label`"),
        (&EMPTY, "`Points` takes no items, not `Label`"),
    ] {
        let label = element(file(), &LABEL, 40, vec![]);
        let points = element(file(), ty, 20, vec![children(file(), 30, vec![label])]);
        let (_, diagnostics) = graph("Series", vec![points]);
        assert_eq!(reported(&diagnostics), [at(expected, 40)]);
    }
}

// A problem reported by the front end stays at its own position in a value collection.
#[test]
fn value_collection_keeps_a_front_end_problem() {
    let problem = artic_diagnostics::Diagnostic::error(span(file(), 35, 36), "bad item");
    let member = content(
        file(),
        30,
        vec![artic_view::document::Content::Unsupported(problem.into())],
    );
    let (_, diagnostics) = graph("Series", vec![element(file(), &POINTS, 20, vec![member])]);
    assert_eq!(reported(&diagnostics), [at("bad item", 35)]);
}
