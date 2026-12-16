// Integration tests for `#[derive(UiType)]`: derived types reach the registry with the
// descriptors their fields describe, and their generated `Default` and `Object` impls work.

use artic_core::event::Event;
use artic_core::property::{Affects, Inheritance, Precedence, Property, PropertyKey};
use artic_core::tree::{Handle, NodeId, TreeKind, UiTree};
use artic_core::{RustExpr, ToRust};
use artic_element::{Child, Children};
use artic_macros::{UiProperties, UiType};
use artic_registry as registry_alias;
use artic_registry::{
    ANOTHER_OBJECT, AttachedTarget, ContentInfo, ContentMethod, OverrideDefaults, PropertyAccess,
    PropertyGroup, PropertyRef, Registry, TypeInfo, TypeKind, UiCollection, UiType, UiValue,
    ValueError, Whitespace,
};
use pretty_assertions::assert_eq;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::str::FromStr;

mod r#type {
    #[artic_macros::ui_static(expose)]
    pub const WIDE: f32 = 36.0;

    #[artic_macros::ui_static]
    pub static TALL: f32 = 48.0;
}

// The defining module and item spellings identify a constant and an immutable static.
#[test]
fn static_items_register_their_defining_paths_and_types() {
    use artic_registry::StaticReach;
    use std::any::TypeId;
    let registry = Registry::from_link_time()
        .unwrap()
        .with_static_reach(StaticReach::Every);

    for (path, exposed, number) in [
        ("derive::r#type::WIDE", true, r#type::WIDE),
        ("derive::r#type::TALL", false, r#type::TALL),
    ] {
        let item = registry.static_by_rust_path(path).unwrap();
        assert_eq!(item.value_type, "f32");
        assert_eq!((item.value_type_id)(), TypeId::of::<f32>());
        assert_eq!(item.exposed, exposed);
        assert_eq!(item.value.unwrap().getter::<f32>().unwrap()(), number);
    }
}

// Stand-ins for value types: the real geometry, brush and pointer types live in crates above the
// macros, which these tests can't depend on. They only need to parse from text, write themselves as
// Rust, be written as text and have defaults.

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Thickness(f32);

impl Thickness {
    const ZERO: Thickness = Thickness(0.0);
}

impl FromStr for Thickness {
    type Err = std::num::ParseFloatError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Thickness)
    }
}

impl ToRust for Thickness {
    fn to_rust(&self, out: &mut RustExpr) {
        out.call(env!("CARGO_CRATE_NAME"), "Thickness", &[&self.0]);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct CornerRadius(f32);

impl FromStr for CornerRadius {
    type Err = std::num::ParseFloatError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(CornerRadius)
    }
}

impl ToRust for CornerRadius {
    fn to_rust(&self, out: &mut RustExpr) {
        out.call(env!("CARGO_CRATE_NAME"), "CornerRadius", &[&self.0]);
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Brush(String);

impl FromStr for Brush {
    type Err = std::convert::Infallible;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(Brush(text.to_owned()))
    }
}

impl ToRust for Brush {
    fn to_rust(&self, out: &mut RustExpr) {
        out.call(env!("CARGO_CRATE_NAME"), "Brush", &[&self.0]);
    }
}

artic_core::text_value!(Thickness, CornerRadius, Brush);

#[derive(Debug)]
struct PointerEvent;

#[derive(Debug, Default)]
struct Layout;

/// The `Border` from the spec's §3, with `affects` added.
#[derive(Debug, UiType)]
struct Border {
    _layout: Layout,
    #[ui(content)]
    child: Property<Option<NodeId>>,
    #[ui(default = Thickness::ZERO, affects = layout)]
    padding: Property<Thickness>,
    #[ui(affects = render)]
    background: Property<Option<Brush>>,
    #[ui(affects = render)]
    corner_radius: Property<CornerRadius>,
    #[ui]
    pointer_pressed: Event<PointerEvent>,
}

/// A collection that keeps the children pushed into it.
#[derive(Debug, Default)]
struct Items(Vec<NodeId>);

impl UiCollection for Items {
    fn push_child(
        tree: &mut UiTree,
        owner: NodeId,
        child: NodeId,
        field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
    ) -> Result<(), ValueError> {
        field(tree, owner)
            .ok_or(ValueError::WrongNode)?
            .0
            .push(child);
        Ok(())
    }
}

#[derive(Debug, UiType)]
struct ItemList {
    #[ui(content)]
    children: Items,
}

#[derive(Debug, UiType)]
#[ui(whitespace = "significant")]
struct Run {
    #[ui(content)]
    text: Property<String>,
}

static FONT_SIZE: PropertyKey<f32> =
    PropertyKey::new("FontSize", Affects::LAYOUT, Inheritance::Replace);

#[derive(Debug, UiType)]
struct Window {
    #[ui(key = FONT_SIZE, default = 14.0)]
    font_size: Property<f32>,
}

#[derive(Debug, UiType)]
struct TextBlock {
    #[ui(key = FONT_SIZE)]
    font_size: Property<f32>,
}

/// Looks `name` up in the default namespace of a registry built from every linked type.
fn lookup(name: &str) -> &'static TypeInfo {
    let registry = Registry::from_link_time().expect("no duplicates");
    registry
        .type_by_name("derive", name)
        .found()
        .expect("the type is registered")
}

// The spec's `Border` is registered with its four properties, its event and its content field.
#[test]
fn border_is_registered_with_its_members() {
    let border = lookup("Border");

    let properties: Vec<(&str, &str, Affects)> = border
        .properties
        .iter()
        .map(|property| (property.name, property.field, property.affects))
        .collect();
    assert_eq!(
        properties,
        [
            ("Child", "child", Affects::NONE),
            ("Padding", "padding", Affects::LAYOUT),
            ("Background", "background", Affects::RENDER),
            ("CornerRadius", "corner_radius", Affects::RENDER),
        ]
    );
    assert_eq!(
        border
            .events
            .iter()
            .map(|event| event.name)
            .collect::<Vec<_>>(),
        ["PointerPressed"]
    );
    assert!(border.rust_path.ends_with("::Border"));
    assert!(std::ptr::eq(border, Border::TYPE_INFO));
}

// The descriptor's constructor creates a node of the type with its default values.
#[test]
fn new_creates_a_node_with_defaults() {
    let mut tree = UiTree::new();

    let node = (lookup("Border").new.expect("created from defaults"))(&mut tree);

    let border = tree.get_as::<Border>(node).expect("a Border node");
    assert_eq!(border.child.get(), None);
    assert_eq!(border.background.get(), None);
    assert_eq!(border.corner_radius.get(), CornerRadius(0.0));
    let _ = &border.pointer_pressed;
}

// `default = expr` fills the property's Default level.
#[test]
fn default_expression_sets_the_default_level() {
    let border = Border::default();

    assert_eq!(border.padding.get(), Thickness::ZERO);
    assert_eq!(border.padding.effective_source(), Precedence::Default);
    assert_eq!(
        Window::default().font_size.get(),
        14.0,
        "differs from f32's own default"
    );
}

// A collection field is the type's content, which is how children reach it.
#[test]
fn collection_field_is_the_content() {
    let list = lookup("ItemList");

    assert!(matches!(list.content, Some(ContentInfo::Collection { .. })));
    assert!(ItemList::default().children.0.is_empty());
}

// `whitespace = "significant"` reaches the descriptor.
#[test]
fn whitespace_setting_reaches_the_descriptor() {
    assert_eq!(lookup("Run").whitespace, Whitespace::Significant);
    assert_eq!(lookup("Border").whitespace, Whitespace::Collapse);
}

// Two types that share a key inherit from each other through the logical tree, and the key's
// metadata reaches both descriptors.
#[test]
fn shared_key_inherits_across_types() {
    let mut tree = UiTree::new();
    let window = (Window::TYPE_INFO.new.expect("created from defaults"))(&mut tree);
    let text = (TextBlock::TYPE_INFO.new.expect("created from defaults"))(&mut tree);

    tree.add_child(TreeKind::Logical, window, text);
    tree.get_as::<Window>(window)
        .expect("a Window")
        .font_size
        .set(20.0);

    assert_eq!(
        tree.get_as::<TextBlock>(text)
            .expect("a TextBlock")
            .font_size
            .get(),
        20.0
    );
    assert_eq!(TextBlock::TYPE_INFO.properties[0].name, "FontSize");
    assert!(TextBlock::TYPE_INFO.properties[0].inherits);
}

/// A panel owning two attached properties: `Row`, set on its children, and `Label`, set anywhere.
#[derive(Debug, UiType)]
#[ui(attached(name = "Row", ty = usize, affects = layout, target = children))]
#[ui(attached(name = "Label", ty = String, default = "unnamed".to_owned(), target = any))]
struct Grid {
    #[ui]
    columns: Property<usize>,
}

// Attached properties reach the registry, found by their owner and name, with their targets.
#[test]
fn attached_property_is_found_by_owner_and_name() {
    let registry = Registry::from_link_time().expect("no duplicates");
    let grid = lookup("Grid");

    let row = registry.attached_property(grid, "Row").expect("Grid.Row");
    let label = registry
        .attached_property(grid, "Label")
        .expect("Grid.Label");

    assert_eq!(
        (row.value_type, row.target),
        ("usize", AttachedTarget::ChildrenOfOwner)
    );
    assert_eq!(
        (label.value_type, label.target),
        ("String", AttachedTarget::Any)
    );
    assert!(registry.attached_property(grid, "Columns").is_none());
}

// The generated helpers set and read an attached value on another type's node, and a local value
// overrides a style value until it's cleared.
#[test]
fn attached_helpers_set_and_read_with_precedence() {
    let mut tree = UiTree::new();
    let border = (Border::TYPE_INFO.new.expect("created from defaults"))(&mut tree);
    assert_eq!(Grid::row(&tree, border), 0);
    assert_eq!(Grid::label(&tree, border), "unnamed");

    Grid::set_row(&mut tree, border, 3);
    assert_eq!(Grid::row(&tree, border), 3);

    let row = tree.attached_property(border, Grid::ROW);
    row.set_at(Precedence::StyleSetter, 2);
    assert_eq!(
        Grid::row(&tree, border),
        3,
        "a local value overrides a style value"
    );
    row.clear(Precedence::Local);
    assert_eq!(Grid::row(&tree, border), 2);
}

/// An owner of an optional attached width.
#[derive(Debug, UiType)]
#[ui(attached(name = "Width", ty = Option<f32>, target = any))]
struct Sizing;

/// A node whose width can be cleared with null.
#[derive(Debug, UiType)]
struct OptionalWidth {
    #[ui]
    width: Property<Option<f32>>,
}

// An item must supply the inner type of a property, value field or attached property.
#[test]
fn descriptors_identify_the_inner_value_type() {
    use std::any::TypeId;

    let property =
        |info: &TypeInfo, name| (info.property(name).unwrap().info.value_type_id.unwrap())();
    let width = Sizing::TYPE_INFO.attached_property("Width").unwrap();

    assert_eq!(property(Window::TYPE_INFO, "FontSize"), TypeId::of::<f32>());
    assert_eq!(
        property(OptionalWidth::TYPE_INFO, "Width"),
        TypeId::of::<f32>()
    );
    assert_eq!((width.value_type_id.unwrap())(), TypeId::of::<f32>());
    assert_eq!(property(Stop::TYPE_INFO, "Offset"), TypeId::of::<f32>());
    assert_eq!(
        property(Border::TYPE_INFO, "Padding"),
        TypeId::of::<Thickness>()
    );
}

// Properties, value fields, and attached properties report whether their type takes null.
#[test]
fn derived_descriptors_mark_only_optional_values_nullable() {
    let property = |info: &TypeInfo, name| info.property(name).expect("a property").info.nullable;
    let registry = Registry::from_link_time().expect("no duplicates");
    let attached = |info, name| {
        registry
            .attached_property(info, name)
            .expect("attached")
            .nullable
    };

    assert!(property(Localize::TYPE_INFO, "Fallback"));
    assert!(!property(Gauge::TYPE_INFO, "Low"));
    assert!(property(Stop::TYPE_INFO, "Label"));
    assert!(!property(Stop::TYPE_INFO, "Offset"));
    assert!(attached(Sizing::TYPE_INFO, "Width"));
    assert!(!attached(Grid::TYPE_INFO, "Row"));
}

/// An owner of an attached property whose name is a keyword in snake_case.
#[derive(Debug, UiType)]
#[ui(attached(name = "TYPE", ty = usize, target = any))]
struct Typed;

// A name whose getter is a keyword gets it as a raw identifier: `r#type`, beside `set_type`.
#[test]
fn keyword_attached_name_gets_a_raw_getter() {
    let mut tree = UiTree::new();
    let border = (Border::TYPE_INFO.new.expect("created from defaults"))(&mut tree);

    Typed::set_type(&mut tree, border, 3);

    assert_eq!(Typed::r#type(&tree, border), 3);
}

// An attached key carries the metadata its declaration gives.
#[test]
fn attached_key_carries_its_metadata() {
    assert_eq!(Grid::ROW.key().name(), "Row");
    assert_eq!(Grid::ROW.key().affects(), Affects::LAYOUT);
    assert_eq!(Grid::LABEL.key().affects(), Affects::NONE);
    assert_eq!(Grid::LABEL.default_value(), "unnamed");
}

/// An owner of one inheriting attached property, as a platform family owner is.
#[derive(Debug, UiType)]
#[ui(attached(name = "Accent", ty = u32, affects = layout | render, target = any, inherits))]
struct Theme;

// An inheriting attached property set on an element reaches its logical descendants, and its key
// carries both stages.
#[test]
fn attached_property_inherits_through_the_logical_tree() {
    let mut tree = UiTree::new();
    let outer = (Border::TYPE_INFO.new.expect("created from defaults"))(&mut tree);
    let inner = (Border::TYPE_INFO.new.expect("created from defaults"))(&mut tree);
    tree.add_child(TreeKind::Logical, outer, inner);

    Theme::set_accent(&mut tree, outer, 7);

    assert_eq!(Theme::accent(&tree, inner), 7);
    assert_eq!(
        Theme::ACCENT.key().affects(),
        Affects::LAYOUT | Affects::RENDER
    );
    assert!(Theme::ACCENT.key().inherits());
}

/// A value provider with one positional argument and an optional named one.
#[derive(Debug, UiType)]
#[ui(value_provider(positional(key)))]
struct Localize {
    #[ui]
    key: Property<String>,
    #[ui]
    fallback: Property<Option<String>>,
}

/// A value provider without arguments.
#[derive(Debug, UiType)]
#[ui(value_provider)]
struct Nothing;

// A value provider's schema lists its positional arguments in order, and every property as a
// named argument, with the names and value types of its properties.
#[test]
fn value_provider_schema_is_registered() {
    let schema = |info: &TypeInfo| {
        let extension = info.value_provider.expect("a value provider");
        let arguments = |arguments: &[artic_registry::ArgInfo]| {
            arguments
                .iter()
                .map(|argument| (argument.name, argument.value_type))
                .collect::<Vec<_>>()
        };
        (arguments(extension.positional), arguments(extension.named))
    };

    assert_eq!(
        schema(lookup("Localize")),
        (
            vec![("Key", "String")],
            vec![("Key", "String"), ("Fallback", "Option < String >")]
        )
    );
    assert_eq!(schema(lookup("Nothing")), (vec![], vec![]));
    assert!(lookup("Border").value_provider.is_none());
}

/// A property group two widgets share.
#[derive(Debug, artic_macros::UiProperties)]
struct Common {
    #[ui(affects = layout)]
    margin: Property<i32>,
    #[ui(default = true, inherits)]
    enabled: Property<bool>,
}

/// An owner whose attached properties are named like the setter's other parameters.
#[derive(Debug, UiType)]
#[ui(attached(name = "Node", ty = usize, target = any), attached(name = "Tree", ty = usize, target = any))]
struct Dock;

// An attached property named `Node` or `Tree` gets a setter whose value parameter doesn't clash
// with its `node` and `tree` parameters.
#[test]
fn attached_named_like_setter_parameters() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Dock));

    Dock::set_node(&mut tree, node, 3);
    Dock::set_tree(&mut tree, node, 4);

    assert_eq!((Dock::node(&tree, node), Dock::tree(&tree, node)), (3, 4));
}

/// A property group that reaches the registry through a path of its own.
#[derive(Debug, UiProperties)]
#[ui(crate = "registry_alias")]
struct Spacing {
    #[ui]
    gap: Property<i32>,
}

// A group takes `#[ui(crate = "...")]` like a type, for crates that reach artic through a
// re-export.
#[test]
fn group_takes_a_crate_path() {
    assert_eq!(<Spacing as PropertyGroup>::PROPERTIES.len(), 1);
}

/// A widget that flattens `Common` and adds a property of its own.
#[derive(Debug, UiType)]
struct Widget {
    #[ui(flatten)]
    common: Common,
    #[ui]
    size: Property<i32>,
}

/// Another widget, to check that a group's inheriting property crosses types.
#[derive(Debug, UiType)]
struct Gadget {
    #[ui(flatten)]
    common: Common,
}

// A flattened group's properties are registered as the type's, with its field, and visited: the
// tree frees all three with the node.
#[test]
fn flattened_group_is_registered_and_visited() {
    let info = <Widget as UiType>::TYPE_INFO;
    assert_eq!(info.groups[0].field, "common");
    assert_eq!(
        info.property("Margin").map(|found| found.group),
        Some(Some("common"))
    );
    assert_eq!(info.property("Size").map(|found| found.group), Some(None));

    let baseline = artic_core::reactive::live_counts();
    let mut tree = UiTree::new();
    let widget = tree.alloc(Box::new(Widget::default()));
    tree.free(widget);
    assert_eq!(
        artic_core::reactive::live_counts(),
        baseline,
        "freeing disposes only the properties visited"
    );
}

// A group names its methods trait by the module it's defined in.
#[test]
fn group_names_its_methods_trait() {
    assert_eq!(
        <Widget as UiType>::TYPE_INFO.groups[0].methods,
        "derive::CommonMethods"
    );
}

// A group's inheriting property uses one key, so it inherits across the types that flatten it.
#[test]
fn group_property_inherits_across_types() {
    let mut tree = UiTree::new();
    let widget = tree.alloc(Box::new(Widget::default()));
    let gadget = tree.alloc(Box::new(Gadget::default()));
    tree.add_child(TreeKind::Logical, widget, gadget);

    tree.get_as::<Widget>(widget)
        .unwrap()
        .common
        .enabled
        .set(false);

    assert!(!tree.get_as::<Gadget>(gadget).unwrap().common.enabled.get());
}

/// A node whose enabled flag every ancestor must allow.
#[derive(Debug, UiType)]
struct Switch {
    #[ui(default = true, inherits = and)]
    enabled: Property<bool>,
}

// A combining property ANDs with its ancestor's: a disabled Switch disables a child Switch that
// enables itself, until the parent is enabled again.
#[test]
fn combining_property_ands_with_its_ancestor() {
    let mut tree = UiTree::new();
    let parent = tree.alloc(Box::new(Switch::default()));
    let child = tree.alloc(Box::new(Switch::default()));
    tree.add_child(TreeKind::Logical, parent, child);
    tree.get_as::<Switch>(child).unwrap().enabled.set(true);
    let enabled = |tree: &UiTree| tree.get_as::<Switch>(child).unwrap().enabled.get();

    tree.get_as::<Switch>(parent).unwrap().enabled.set(false);
    assert!(!enabled(&tree));
    tree.get_as::<Switch>(parent).unwrap().enabled.set(true);
    assert!(enabled(&tree));
}

#[derive(Debug, UiType)]
#[ui(override_defaults)]
struct Gauge {
    #[ui(default = 1)]
    low: Property<i32>,
    #[ui(default = 2)]
    high: Property<i32>,
}

impl OverrideDefaults for Gauge {
    fn override_defaults(&self) {
        self.high.set_default(self.low.get() + 10);
    }
}

// The hook runs after every field has its declared default, so it can read them.
#[test]
fn override_defaults_runs_after_field_defaults() {
    let gauge = Gauge::default();

    assert_eq!((gauge.low.get(), gauge.high.get()), (1, 11));
}

// A property marked `content` is the type's content, as its own property.
#[test]
fn content_child_on_a_field() {
    assert!(matches!(
        lookup("Border").content,
        Some(ContentInfo::Property(PropertyRef { group: None, info })) if info.name == "Child"
    ));
}

// A collection field marked `content` is the type's content, by its field name.
#[test]
fn content_children_on_a_field() {
    assert!(matches!(
        lookup("ItemList").content,
        Some(ContentInfo::Collection {
            field: "children",
            ..
        })
    ));
}

// A collection that isn't `Child` takes any number of children, through a method named after it.
#[test]
fn other_collection_content_takes_children() {
    assert!(matches!(
        lookup("ItemList").content,
        Some(ContentInfo::Collection {
            method: Some(ContentMethod::Children),
            ..
        })
    ));
}

#[derive(Debug, UiProperties)]
struct Labeled {
    #[ui(content)]
    label: Property<String>,
}

#[derive(Debug, UiType)]
struct Tag {
    #[ui(flatten)]
    labeled: Labeled,
}

// Content marked in a group reaches the type as that group's property.
#[test]
fn content_property_in_a_group() {
    assert!(matches!(
        <Tag as UiType>::TYPE_INFO.content,
        Some(ContentInfo::Property(PropertyRef { group: Some("labeled"), info })) if info.name == "Label"
    ));
}

// The generated `add_child` reaches the content field of the node it's given.
#[test]
fn add_child_pushes_into_the_content_field() {
    let mut tree = UiTree::new();
    let panel = (lookup("ItemList").new.expect("created from defaults"))(&mut tree);
    let child = tree.alloc(Box::new(ItemList::default()));
    let Some(ContentInfo::Collection { add_child, .. }) = lookup("ItemList").content else {
        panic!("a collection");
    };

    add_child(&mut tree, panel, child).expect("added");

    assert_eq!(tree.get_as::<ItemList>(panel).unwrap().children.0, [child]);
}

// Given a node of another type, `add_child` refuses before changing anything.
#[test]
fn add_child_refuses_another_type() {
    let mut tree = UiTree::new();
    let other = (lookup("Border").new.expect("created from defaults"))(&mut tree);
    let child = tree.alloc(Box::new(ItemList::default()));
    let Some(ContentInfo::Collection { add_child, .. }) = lookup("ItemList").content else {
        panic!("a collection");
    };

    assert_eq!(
        add_child(&mut tree, other, child),
        Err(ValueError::WrongNode)
    );
}

#[derive(Debug, UiType)]
#[ui(attached(name = "Size", ty = f32, default = 14.0, affects = layout, target = any, inherits))]
struct Text;

#[derive(Debug, UiType)]
struct Label {
    #[ui(key = Text::SIZE)]
    size: Property<f32>,
}

// A field that shares an attached key starts at its default, and is the attached property: a value
// set either way reads back both ways, and a parent's attached value reaches it.
#[test]
fn key_takes_an_attached_key() {
    let mut tree = UiTree::new();
    let parent = tree.alloc(Box::new(Text));
    let label = tree.alloc(Box::new(Label::default()));
    tree.add_child(TreeKind::Logical, parent, label);
    let field = |tree: &UiTree| tree.get_as::<Label>(label).expect("a label").size.get();

    assert_eq!(field(&tree), 14.0);
    Text::set_size(&mut tree, parent, 20.0);
    assert_eq!(field(&tree), 20.0);
    Text::set_size(&mut tree, label, 30.0);
    assert_eq!(field(&tree), 30.0);
    assert_eq!(Text::size(&tree, label), 30.0);
    assert_eq!(lookup("Label").properties[0].name, "Size");
}

static WIDTH: PropertyKey<f32> = PropertyKey::new("Width", Affects::LAYOUT, Inheritance::None);
const WIDTH_KEY: &PropertyKey<f32> = &WIDTH;

#[derive(Debug, UiType)]
struct Sized {
    #[ui(key = WIDTH_KEY, default = 3.0)]
    width: Property<f32>,
}

// A property key reached through a reference-typed constant still takes a `default`.
#[test]
fn key_through_a_reference_takes_a_default() {
    assert_eq!(Sized::default().width.get(), 3.0);
}

// A derived type's namespace is its crate: this test crate, `derive`.
#[test]
fn derived_namespace_is_the_crate() {
    assert_eq!(
        <Border as artic_registry::UiType>::TYPE_INFO.namespace(),
        "derive"
    );
}

// Builder calls write the same values, at the same precedence, as setting the fields directly.
#[test]
fn builder_matches_direct_set() {
    let built = Border::new()
        .padding(Thickness(4.0))
        .background(Brush("red".to_owned()))
        .corner_radius(CornerRadius(2.0));

    let direct = Border::default();
    direct.padding.set(Thickness(4.0));
    direct.background.set(Some(Brush("red".to_owned())));
    direct.corner_radius.set(CornerRadius(2.0));

    assert_eq!(built.padding.get(), direct.padding.get());
    assert_eq!(built.background.get(), direct.background.get());
    assert_eq!(built.corner_radius.get(), direct.corner_radius.get());
    for (built, direct) in [
        (
            built.padding.effective_source(),
            direct.padding.effective_source(),
        ),
        (
            built.background.effective_source(),
            direct.background.effective_source(),
        ),
        (
            built.corner_radius.effective_source(),
            direct.corner_radius.effective_source(),
        ),
    ] {
        assert_eq!((built, direct), (Precedence::Local, Precedence::Local));
    }
}

// `new` gives every property its default, as `Default` does.
#[test]
fn new_is_the_default() {
    let border = Border::new();

    assert_eq!(border.padding.get(), Thickness::ZERO);
    assert_eq!(border.padding.effective_source(), Precedence::Default);
}

// `build` adds the node to the tree and returns a handle to it, values included.
#[test]
fn build_adds_the_node_to_the_tree() {
    let mut tree = UiTree::new();

    let border: Handle<Border> = Border::new().padding(Thickness(8.0)).build(&mut tree);

    assert_eq!(border.get(&tree).padding.get(), Thickness(8.0));
    assert!(tree.get_as::<Border>(border.id()).is_some());
}

// A field with a shared key gets a method that writes its own property at the local level.
#[test]
fn shared_key_method_sets_local() {
    let block = TextBlock::new().font_size(20.0);

    assert_eq!(block.font_size.get(), 20.0);
    assert_eq!(block.font_size.effective_source(), Precedence::Local);
}

/// A type with a raw-identifier field, as a UI language's `Type` property would be.
#[derive(Debug, UiType)]
struct Input {
    #[ui]
    r#type: Property<String>,
}

// A raw-identifier field keeps its raw name as a method.
#[test]
fn raw_identifier_field_gets_a_method() {
    let input = Input::new().r#type("password");

    assert_eq!(input.r#type.get(), "password");
}

// A property with its own key gets a public constant for that key, named after the field.
#[test]
fn own_key_has_a_public_constant() {
    let border = Border::new();

    assert!(std::ptr::eq(Border::PADDING, border.padding.key()));
    assert_eq!(Border::CORNER_RADIUS.name(), "CornerRadius");
    assert_eq!(Input::TYPE.name(), "Type");
}

/// A single-child element, as `Border` holds its child.
#[derive(Debug, UiType)]
struct Frame {
    #[ui(content)]
    child: Child,
}

/// A panel, as `ItemList` holds its children.
#[derive(Debug, UiType)]
struct Panel {
    #[ui(content)]
    children: Children,
}

// `.children` builds the node, then links each child in order.
#[test]
fn children_builder_links_in_order() {
    let mut tree = UiTree::new();
    let first = Frame::new().build(&mut tree);
    let second = Frame::new().build(&mut tree);

    let panel = Panel::new()
        .children([first.id(), second.id()])
        .build(&mut tree);

    assert_eq!(
        tree.children(TreeKind::Logical, panel.id())
            .collect::<Vec<_>>(),
        [first.id(), second.id()]
    );
}

// `.child` links the one child in both trees.
#[test]
fn child_builder_links_in_both_trees() {
    let mut tree = UiTree::new();
    let leaf = Frame::new().build(&mut tree);

    let frame = Frame::new().child(leaf).build(&mut tree);

    for kind in TreeKind::ALL {
        assert_eq!(
            tree.children(kind, frame.id()).collect::<Vec<_>>(),
            [leaf.id()]
        );
    }
}

// A child that isn't in the tree is a bug in the calling code, and `build` panics.
#[test]
#[should_panic(expected = "isn't in the tree")]
fn build_panics_on_a_child_not_in_the_tree() {
    let mut tree = UiTree::new();
    let leaf = Frame::new().build(&mut tree);
    tree.free(leaf.id());

    let _ = Frame::new().child(leaf).build(&mut tree);
}

// A child listed twice would be linked twice and end up once, so `build` panics.
#[test]
#[should_panic(expected = "listed twice")]
fn build_panics_on_a_repeated_child() {
    let mut tree = UiTree::new();
    let leaf = Frame::new().build(&mut tree);

    let _ = Panel::new().children([leaf, leaf]).build(&mut tree);
}

// The checks run before the node is allocated, so a failed build leaves the tree as it was.
#[test]
fn failed_build_allocates_nothing() {
    let mut tree = UiTree::new();
    let leaf = Frame::new().build(&mut tree);
    let before = tree.len();

    let result = catch_unwind(AssertUnwindSafe(|| {
        Panel::new().children([leaf, leaf]).build(&mut tree)
    }));

    assert!(result.is_err());
    assert_eq!(tree.len(), before);
}

// A flattened group's methods set its properties at the local level, beside the type's own.
#[test]
fn group_methods_set_local() {
    let widget = Widget::new().margin(3).enabled(false).size(2);

    assert_eq!(widget.common.margin.get(), 3);
    assert!(!widget.common.enabled.get());
    assert_eq!(widget.common.margin.effective_source(), Precedence::Local);
    assert_eq!(widget.size.get(), 2);
}

// A group names its methods trait, and its keys have public names on it.
#[test]
fn group_describes_its_trait_and_keys() {
    assert!(<Common as PropertyGroup>::METHODS.ends_with("::CommonMethods"));
    assert_eq!(Common::MARGIN.name(), "Margin");
}

// A required field is an argument of `new`, every other field starts at its default with the
// type's own defaults applied, and the registry can't create the type.
#[test]
fn required_field_is_an_argument_of_new() {
    #[derive(Debug, UiType)]
    #[ui(override_defaults)]
    struct Login {
        #[ui(required)]
        session: u32,
        #[ui(default = 2.0)]
        width: Property<f32>,
        #[ui(required)]
        user: String,
        attempts: u8,
    }

    impl OverrideDefaults for Login {
        fn override_defaults(&self) {
            self.width.set_default(3.0);
        }
    }

    let login = Login::new(7, "ada".to_owned());

    assert_eq!(
        (
            login.session,
            login.width.get(),
            login.user.as_str(),
            login.attempts
        ),
        (7, 3.0, "ada", 0)
    );
    assert!(Login::TYPE_INFO.new.is_none());
}

/// The loader's access to the attached property `name` that `owner` declares.
fn attached_access_of(owner: &'static TypeInfo, name: &str) -> &'static PropertyAccess {
    let info = owner
        .attached_property(name)
        .expect("the attached property is registered");
    info.access.expect("the access feature is on")
}

// An attached property set only on its owner's children is written through its access on any
// node, at the level the loader passes: whether the node may hold it is the loader's check.
#[test]
fn attached_access_writes_at_the_level_on_any_node() {
    let mut tree = UiTree::new();
    let border = (Border::TYPE_INFO.new.expect("created from defaults"))(&mut tree);
    let row = attached_access_of(Grid::TYPE_INFO, "Row");

    (row.set_text)(&mut tree, border, "2", Precedence::StyleSetter).expect("2 is a row");
    (row.set_text)(&mut tree, border, "3", Precedence::Local).expect("3 is a row");
    assert_eq!(
        Grid::row(&tree, border),
        3,
        "a local value overrides a style value"
    );

    (row.clear)(&mut tree, border, Precedence::Local).expect("a live node");
    assert_eq!(Grid::row(&tree, border), 2);
}

// An attached property whose type isn't an `Option` refuses null with its name.
#[test]
fn attached_access_refuses_null_for_a_plain_type() {
    let mut tree = UiTree::new();
    let border = (Border::TYPE_INFO.new.expect("created from defaults"))(&mut tree);
    let label = attached_access_of(Grid::TYPE_INFO, "Label");

    assert_eq!(
        (label.set_null)(&mut tree, border, Precedence::Local),
        Err(ValueError::NotNullable { property: "Label" })
    );
}

/// The loader's access to `property` of `type_info`, an own property or a group's.
fn access_of(type_info: &'static TypeInfo, property: &str) -> &'static PropertyAccess {
    let info = type_info
        .property(property)
        .expect("the property is registered")
        .info;
    info.access.expect("the access feature is on")
}

// The default text parser reads the thickness and the loader sets it at the given level.
#[test]
fn set_text_parses_and_sets_at_the_level() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Border::default()));
    let padding = access_of(Border::TYPE_INFO, "Padding");

    (padding.set_text)(&mut tree, node, "4", Precedence::StyleSetter).expect("4 is a Thickness");

    let border = tree.get_as::<Border>(node).expect("a Border node");
    assert_eq!(border.padding.get(), Thickness(4.0));
    assert_eq!(border.padding.effective_source(), Precedence::StyleSetter);
}

// A `Property<Option<V>>` parses a `V` from text and holds `Some` of it.
#[test]
fn set_text_on_an_optional_property_sets_some() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Border::default()));

    (access_of(Border::TYPE_INFO, "Background").set_text)(
        &mut tree,
        node,
        "#3B82F6",
        Precedence::Local,
    )
    .expect("any text");

    let border = tree.get_as::<Border>(node).expect("a Border node");
    assert_eq!(border.background.get(), Some(Brush("#3B82F6".to_owned())));
}

// Text that doesn't parse is refused with the value type and the parser's message, and leaves
// the property as it was.
#[test]
fn set_text_reports_what_did_not_parse() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Border::default()));

    let error = (access_of(Border::TYPE_INFO, "Padding").set_text)(
        &mut tree,
        node,
        "wide",
        Precedence::Local,
    )
    .expect_err("wide isn't a number");

    assert_eq!(
        error,
        ValueError::Parse {
            expected: "Thickness",
            message: "invalid float literal".to_owned(),
        }
    );
    assert_eq!(
        tree.get_as::<Border>(node)
            .map(|border| border.padding.get()),
        Some(Thickness::ZERO)
    );
}

// A node is the value of a property that holds one, and refused by a property of another type.
#[test]
fn set_node_takes_a_node_only_where_the_value_is_one() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Border::default()));
    let child = tree.alloc(Box::new(Border::default()));

    (access_of(Border::TYPE_INFO, "Child").set_node)(&mut tree, node, child, Precedence::Local)
        .expect("a node property");
    let refused = (access_of(Border::TYPE_INFO, "Padding").set_node)(
        &mut tree,
        node,
        child,
        Precedence::Local,
    );

    assert_eq!(
        tree.get_as::<Border>(node).map(|border| border.child.get()),
        Some(Some(child))
    );
    assert_eq!(
        refused,
        Err(ValueError::WrongType {
            expected: "Thickness",
            found: "an element",
        })
    );
}

// Text is refused by a property whose value is a node.
#[test]
fn set_text_on_a_node_property_is_refused() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Border::default()));

    let refused =
        (access_of(Border::TYPE_INFO, "Child").set_text)(&mut tree, node, "x", Precedence::Local);

    assert_eq!(
        refused,
        Err(ValueError::WrongType {
            expected: "NodeId",
            found: "text",
        })
    );
}

// Only a `Property<Option<T>>` can be set to null, overriding a lower level's value; another
// property refuses null by its name.
#[test]
fn set_null_takes_only_optional_properties() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Border::default()));
    let background = access_of(Border::TYPE_INFO, "Background");
    (background.set_text)(&mut tree, node, "red", Precedence::StyleSetter).expect("any text");

    (background.set_null)(&mut tree, node, Precedence::Local).expect("an optional property");
    let refused =
        (access_of(Border::TYPE_INFO, "Padding").set_null)(&mut tree, node, Precedence::Local);

    assert_eq!(
        tree.get_as::<Border>(node)
            .map(|border| border.background.get()),
        Some(None)
    );
    assert_eq!(
        refused,
        Err(ValueError::NotNullable {
            property: "Padding"
        })
    );
}

// Clearing a level lets the next one show again, as when a style stops matching.
#[test]
fn clear_empties_one_level() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Border::default()));
    let padding = access_of(Border::TYPE_INFO, "Padding");
    (padding.set_text)(&mut tree, node, "8", Precedence::StyleSetter).expect("8 is a Thickness");
    (padding.set_text)(&mut tree, node, "2", Precedence::Local).expect("2 is a Thickness");

    (padding.clear)(&mut tree, node, Precedence::Local).expect("the node is a Border");

    assert_eq!(
        tree.get_as::<Border>(node)
            .map(|border| border.padding.get()),
        Some(Thickness(8.0))
    );
}

// A group's property has one access, which writes it on every type that flattens the group.
#[test]
fn a_group_property_is_written_on_every_owner() {
    let mut tree = UiTree::new();
    let widget = tree.alloc(Box::new(Widget::default()));
    let gadget = tree.alloc(Box::new(Gadget::default()));
    let margin = access_of(Widget::TYPE_INFO, "Margin");
    assert!(std::ptr::eq(margin, access_of(Gadget::TYPE_INFO, "Margin")));

    (margin.set_text)(&mut tree, widget, "3", Precedence::Local).expect("a Widget holds Common");
    (margin.set_text)(&mut tree, gadget, "5", Precedence::Local).expect("a Gadget holds Common");

    assert_eq!(
        tree.get_as::<Widget>(widget)
            .map(|widget| widget.common.margin.get()),
        Some(3)
    );
    assert_eq!(
        tree.get_as::<Gadget>(gadget)
            .map(|gadget| gadget.common.margin.get()),
        Some(5)
    );
}

// A node without the property, such as one of another type, is refused and left as it was.
#[test]
fn a_node_without_the_property_is_the_wrong_node() {
    let mut tree = UiTree::new();
    let widget = tree.alloc(Box::new(Widget::default()));
    let padding = access_of(Border::TYPE_INFO, "Padding");

    assert_eq!(
        (padding.set_text)(&mut tree, widget, "4", Precedence::Local),
        Err(ValueError::WrongNode)
    );
    assert_eq!(
        (padding.clear)(&mut tree, widget, Precedence::Local),
        Err(ValueError::WrongNode)
    );
}

// A node freed before the loader writes it is the wrong node too: markup never panics the loader.
#[test]
fn a_freed_node_is_the_wrong_node() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Border::default()));
    tree.free(node);

    let refused =
        (access_of(Border::TYPE_INFO, "Padding").set_text)(&mut tree, node, "4", Precedence::Local);

    assert_eq!(refused, Err(ValueError::WrongNode));
}

/// A UI type used as another type's property value, as a value object will be.
#[derive(Debug, PartialEq, UiType)]
struct Badge;

/// A type whose property holds a `Badge`.
#[derive(Debug, UiType)]
struct Holder {
    #[ui]
    badge: Property<Badge>,
}

// A property whose value is a UI type is written as an object, so it refuses text and a node.
#[test]
fn a_ui_type_value_refuses_text_and_a_node() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Holder::default()));
    let child = tree.alloc(Box::new(Border::default()));
    let badge = access_of(Holder::TYPE_INFO, "Badge");

    let text = (badge.set_text)(&mut tree, node, "x", Precedence::Local);
    let element = (badge.set_node)(&mut tree, node, child, Precedence::Local);

    assert_eq!(
        text,
        Err(ValueError::WrongType {
            expected: "Badge",
            found: "text"
        })
    );
    assert_eq!(
        element,
        Err(ValueError::WrongType {
            expected: "Badge",
            found: "an element"
        })
    );
}

// A value that can't be taken is reported before the node is looked at, so the error names the
// value even on a node that is gone.
#[test]
fn a_refused_value_is_reported_before_the_node() {
    let mut tree = UiTree::new();
    let node = tree.alloc(Box::new(Border::default()));
    tree.free(node);

    let text = (access_of(Border::TYPE_INFO, "Padding").set_text)(
        &mut tree,
        node,
        "wide",
        Precedence::Local,
    );

    assert_eq!(
        text,
        Err(ValueError::Parse {
            expected: "Thickness",
            message: "invalid float literal".to_owned(),
        })
    );
}

/// A value with a plain field and an optional one.
#[derive(Debug, Clone, PartialEq, Default, UiType)]
#[ui(value)]
struct Stop {
    #[ui]
    offset: f32,
    #[ui]
    label: Option<String>,
}

/// A value holding other values in a `Vec`.
#[derive(Debug, Clone, PartialEq, Default, UiType)]
#[ui(value)]
struct Gradient {
    #[ui]
    angle: f32,
    #[ui(content)]
    stops: Vec<Stop>,
}

/// A value holding other values in a shared slice, as a brush holds its stops.
#[derive(Debug, Clone, PartialEq, Default, UiType)]
#[ui(value)]
struct SharedGradient {
    #[ui(content)]
    stops: std::sync::Arc<[Stop]>,
}

/// A value that takes its shade from text or a staged object.
#[derive(Debug, Clone, PartialEq, Default, UiType)]
#[ui(value, text)]
struct Ink {
    #[ui]
    shade: usize,
}

impl FromStr for Ink {
    type Err = std::num::ParseIntError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(|shade| Self { shade })
    }
}

impl ToRust for Ink {
    fn to_rust(&self, out: &mut RustExpr) {
        out.struct_literal(env!("CARGO_CRATE_NAME"), "Ink", &[("shade", &self.shade)]);
    }
}

/// A node whose properties hold values.
#[derive(Debug, UiType)]
struct Painter {
    #[ui]
    ink: Property<Ink>,
    #[ui]
    gradient: Property<Gradient>,
    #[ui]
    stop: Property<Option<Stop>>,
}

/// A value staged in the tree, as a UI language stages one before setting its members.
fn stage(tree: &mut UiTree, type_info: &'static TypeInfo) -> NodeId {
    (type_info.new.expect("a value is created from its default"))(tree)
}

// Opting into text preserves the staged object route.
#[test]
fn a_value_takes_text_and_objects() {
    let mut tree = UiTree::new();
    let painter = tree.alloc(Box::new(Painter::default()));
    let ink = access_of(Painter::TYPE_INFO, "Ink");
    let shade = |tree: &UiTree| tree.get_as::<Painter>(painter).map(|p| p.ink.get().shade);

    (ink.set_text)(&mut tree, painter, "12", Precedence::Local).expect("a shade");
    assert_eq!(shade(&tree), Some(12));

    let staged = stage(&mut tree, Ink::TYPE_INFO);
    (access_of(Ink::TYPE_INFO, "Shade").set_text)(&mut tree, staged, "34", Precedence::Local)
        .expect("a shade");
    (ink.set_object)(&mut tree, painter, staged, Precedence::Local).expect("an Ink");
    assert_eq!(shade(&tree), Some(34));
    assert!(!tree.contains(staged));
}

// A value is registered as one, with its plain fields as its properties and its own default.
#[test]
fn a_value_is_registered_with_its_fields() {
    let info = Stop::TYPE_INFO;

    assert_eq!(info.kind, TypeKind::Value);
    assert_eq!(Border::TYPE_INFO.kind, TypeKind::Node);
    assert_eq!(
        info.properties
            .iter()
            .map(|property| (property.name, property.value_type, property.affects))
            .collect::<Vec<_>>(),
        [
            ("Offset", "f32", Affects::NONE),
            ("Label", "Option < String >", Affects::NONE)
        ]
    );
    fn takes_itself<T: UiValue>() {}
    takes_itself::<Stop>();
}

// A value's fields are set in place on the staged value, whatever the level, and cleared to the
// type's default; an optional field can be null.
#[test]
fn a_value_field_is_set_in_place() {
    let mut tree = UiTree::new();
    let stop = stage(&mut tree, Stop::TYPE_INFO);
    let offset = access_of(Stop::TYPE_INFO, "Offset");
    let label = access_of(Stop::TYPE_INFO, "Label");

    (offset.set_text)(&mut tree, stop, "0.5", Precedence::StyleSetter).expect("a number");
    (label.set_text)(&mut tree, stop, "mid", Precedence::Local).expect("any text");
    assert_eq!(
        tree.get_as::<Stop>(stop).cloned(),
        Some(Stop {
            offset: 0.5,
            label: Some("mid".to_owned())
        })
    );

    (label.set_null)(&mut tree, stop, Precedence::Local).expect("an optional field");
    (offset.clear)(&mut tree, stop, Precedence::Local).expect("the node is a Stop");
    assert_eq!(tree.get_as::<Stop>(stop).cloned(), Some(Stop::default()));
}

// A shared slice of values has no child builder method.
#[test]
fn shared_values_have_no_children_method() {
    assert!(matches!(
        SharedGradient::TYPE_INFO.content,
        Some(ContentInfo::Collection { method: None, .. })
    ));
}

// A value's content collects staged values in order, taking each out of the tree.
#[test]
fn a_value_collection_takes_staged_values_in_order() {
    let mut tree = UiTree::new();
    let gradient = stage(&mut tree, Gradient::TYPE_INFO);
    let shared = stage(&mut tree, SharedGradient::TYPE_INFO);
    let offset = access_of(Stop::TYPE_INFO, "Offset");
    let add = |info: &'static TypeInfo| match info.content {
        Some(ContentInfo::Collection { add_child, .. }) => add_child,
        _ => panic!("a collection content"),
    };

    for (owner, info) in [
        (gradient, Gradient::TYPE_INFO),
        (shared, SharedGradient::TYPE_INFO),
    ] {
        for text in ["0", "1"] {
            let stop = stage(&mut tree, Stop::TYPE_INFO);
            (offset.set_text)(&mut tree, stop, text, Precedence::Local).expect("a number");
            (add(info))(&mut tree, owner, stop).expect("a Stop");
            assert!(!tree.contains(stop), "the staged stop was taken out");
        }
    }

    let offsets = |stops: &[Stop]| stops.iter().map(|stop| stop.offset).collect::<Vec<_>>();
    assert_eq!(
        tree.get_as::<Gradient>(gradient)
            .map(|value| offsets(&value.stops)),
        Some(vec![0.0, 1.0])
    );
    assert_eq!(
        tree.get_as::<SharedGradient>(shared)
            .map(|value| offsets(&value.stops)),
        Some(vec![0.0, 1.0])
    );
}

/// A collection that accepts at most two stops from markup.
#[derive(Debug, Clone, Default, UiType)]
#[ui(value)]
struct Pair {
    #[ui(content(max = 2))]
    stops: Vec<Stop>,
}

// A refused batch leaves the owner empty and every item staged.
#[test]
fn capped_collection_refuses_a_batch_before_taking_any_items() {
    let mut tree = UiTree::new();
    let owner = stage(&mut tree, Pair::TYPE_INFO);
    let items = [(); 3].map(|()| stage(&mut tree, Stop::TYPE_INFO));
    let Some(ContentInfo::Collection {
        add_children, max, ..
    }) = Pair::TYPE_INFO.content
    else {
        panic!("a collection");
    };
    assert_eq!(max, Some(2));

    let result = add_children(&mut tree, owner, &items);

    assert_eq!(result, Err(ValueError::TooManyItems { max: 2 }));
    assert!(items.iter().all(|&item| tree.contains(item)));
    assert!(tree.get_as::<Pair>(owner).unwrap().stops.is_empty());
}

// A batch at the cap moves both values into the collection.
#[test]
fn capped_collection_fills_to_the_limit() {
    let mut tree = UiTree::new();
    let owner = stage(&mut tree, Pair::TYPE_INFO);
    let items = [(); 2].map(|()| stage(&mut tree, Stop::TYPE_INFO));
    let Some(ContentInfo::Collection { add_children, .. }) = Pair::TYPE_INFO.content else {
        panic!("a collection");
    };

    add_children(&mut tree, owner, &items).expect("both stops fit");

    assert_eq!(tree.get_as::<Pair>(owner).unwrap().stops.len(), 2);
    assert!(items.iter().all(|&item| !tree.contains(item)));
}

// Adding a stop to a full list leaves the stop staged and the list intact.
#[test]
fn capped_collection_refuses_a_single_item_when_full() {
    let mut tree = UiTree::new();
    let owner = stage(&mut tree, Pair::TYPE_INFO);
    let add = add_child_of(Pair::TYPE_INFO);
    for _ in 0..2 {
        let stop = stage(&mut tree, Stop::TYPE_INFO);
        add(&mut tree, owner, stop).expect("a stop fits");
    }
    let extra = stage(&mut tree, Stop::TYPE_INFO);

    assert_eq!(
        add(&mut tree, owner, extra),
        Err(ValueError::TooManyItems { max: 2 })
    );
    assert!(tree.contains(extra));
    assert_eq!(tree.get_as::<Pair>(owner).unwrap().stops.len(), 2);
}

// A missing field leaves the wrong owner refusal to the collection.
#[test]
fn capped_collection_keeps_the_wrong_owner_error() {
    let mut tree = UiTree::new();
    let owner = stage(&mut tree, Gradient::TYPE_INFO);
    let item = stage(&mut tree, Stop::TYPE_INFO);
    let add = add_child_of(Pair::TYPE_INFO);

    assert_eq!(add(&mut tree, owner, item), Err(ValueError::WrongNode));
    assert!(!tree.contains(item));
}

/// A capped collection that starts with one stop.
#[derive(Debug, Clone, UiType)]
#[ui(value)]
struct PresetPair {
    #[ui(content(max = 2))]
    stops: Vec<Stop>,
}

impl Default for PresetPair {
    fn default() -> Self {
        Self {
            stops: vec![Stop::default()],
        }
    }
}

/// An uncapped shared collection that starts with one stop.
#[derive(Debug, Clone, UiType)]
#[ui(value)]
struct PresetGradient {
    #[ui(content)]
    stops: std::sync::Arc<[Stop]>,
}

impl Default for PresetGradient {
    fn default() -> Self {
        Self {
            stops: [Stop::default()].into(),
        }
    }
}

/// Fills the staged default with the two ordered stops in one batch.
fn fill_preset(info: &'static TypeInfo) -> (UiTree, NodeId) {
    let mut tree = UiTree::new();
    let owner = stage(&mut tree, info);
    let items = ordered_stops().map(|stop| tree.alloc(Box::new(stop)));
    let Some(ContentInfo::Collection { add_children, .. }) = info.content else {
        panic!("a collection");
    };

    add_children(&mut tree, owner, &items).expect("both stops fit");

    assert!(items.iter().all(|&item| !tree.contains(item)));
    (tree, owner)
}

// A batch at the cap replaces the default stop without counting it.
#[test]
fn a_capped_batch_replaces_the_default_stop() {
    let (tree, owner) = fill_preset(PresetPair::TYPE_INFO);
    let pair = tree.get_as::<PresetPair>(owner).unwrap();
    assert_eq!(pair.stops, ordered_stops());
}

// An uncapped batch replaces the shared slice in the order written.
#[test]
fn an_uncapped_batch_replaces_the_default_stop() {
    let (tree, owner) = fill_preset(PresetGradient::TYPE_INFO);
    let gradient = tree.get_as::<PresetGradient>(owner).unwrap();
    assert_eq!(&*gradient.stops, &ordered_stops());
}

// A batch over the cap preserves both the default stop and every staged item.
#[test]
fn a_refused_batch_keeps_the_default_stop() {
    let mut tree = UiTree::new();
    let owner = stage(&mut tree, PresetPair::TYPE_INFO);
    let items = [(); 3].map(|()| stage(&mut tree, Stop::TYPE_INFO));
    let Some(ContentInfo::Collection { add_children, .. }) = PresetPair::TYPE_INFO.content else {
        panic!("a collection");
    };

    let result = add_children(&mut tree, owner, &items);

    assert_eq!(result, Err(ValueError::TooManyItems { max: 2 }));
    assert!(items.iter().all(|&item| tree.contains(item)));
    assert_eq!(
        tree.get_as::<PresetPair>(owner).unwrap().stops,
        [Stop::default()]
    );
}

/// Submits a staged stop followed by a freed id and returns the tree, owner and first id.
fn refuse_stale_batch(info: &'static TypeInfo) -> (UiTree, NodeId, NodeId) {
    let mut tree = UiTree::new();
    let owner = stage(&mut tree, info);
    let [first, _] = ordered_stops();
    let item = tree.alloc(Box::new(first));
    let gone = stale(&mut tree);
    let Some(ContentInfo::Collection { add_children, .. }) = info.content else {
        panic!("a collection");
    };

    let result = add_children(&mut tree, owner, &[item, gone]);

    assert_eq!(result, Err(ValueError::NotStaged(gone)));
    (tree, owner, item)
}

// A vector consumes the first stop but gets its old items back when the second id is stale.
#[test]
fn a_stale_batch_restores_the_default_stop_in_a_vector() {
    let (tree, owner, item) = refuse_stale_batch(PresetPair::TYPE_INFO);
    assert!(!tree.contains(item));
    let pair = tree.get_as::<PresetPair>(owner).unwrap();
    assert_eq!(pair.stops, [Stop::default()]);
}

// A shared slice rejects the stale id before taking the first stop and keeps its old items.
#[test]
fn a_stale_batch_restores_the_default_stop_in_a_shared_slice() {
    let (tree, owner, item) = refuse_stale_batch(PresetGradient::TYPE_INFO);
    assert!(tree.contains(item));
    let gradient = tree.get_as::<PresetGradient>(owner).unwrap();
    assert_eq!(&*gradient.stops, &[Stop::default()]);
}

// Adding one stop leaves the default stop in front of it.
#[test]
fn a_single_item_appends_after_the_default_stop() {
    let mut tree = UiTree::new();
    let owner = stage(&mut tree, PresetPair::TYPE_INFO);
    let [first, second] = ordered_stops();
    let item = tree.alloc(Box::new(first.clone()));
    let add = add_child_of(PresetPair::TYPE_INFO);

    add(&mut tree, owner, item).expect("one more stop fits");

    let extra = tree.alloc(Box::new(second));
    assert_eq!(
        add(&mut tree, owner, extra),
        Err(ValueError::TooManyItems { max: 2 })
    );
    assert!(tree.contains(extra));
    assert_eq!(
        tree.get_as::<PresetPair>(owner).unwrap().stops,
        [Stop::default(), first]
    );
}

// A staged value moves into a property that holds its type, and leaves the tree.
#[test]
fn set_object_moves_a_staged_value_into_the_property() {
    let mut tree = UiTree::new();
    let painter = tree.alloc(Box::new(Painter::default()));
    let staged = stage(&mut tree, Gradient::TYPE_INFO);
    (access_of(Gradient::TYPE_INFO, "Angle").set_text)(&mut tree, staged, "45", Precedence::Local)
        .expect("a number");

    (access_of(Painter::TYPE_INFO, "Gradient").set_object)(
        &mut tree,
        painter,
        staged,
        Precedence::Local,
    )
    .expect("a Gradient");

    assert_eq!(
        tree.get_as::<Painter>(painter)
            .map(|painter| painter.gradient.get().angle),
        Some(45.0)
    );
    assert!(!tree.contains(staged));
}

// An object of another value type, or for a property not taken from objects, is refused, and is
// taken out of the tree all the same.
#[test]
fn set_object_refuses_what_the_property_does_not_take() {
    let mut tree = UiTree::new();
    let painter = tree.alloc(Box::new(Painter::default()));
    let border = tree.alloc(Box::new(Border::default()));
    let gradient = stage(&mut tree, Gradient::TYPE_INFO);
    let another = stage(&mut tree, Gradient::TYPE_INFO);

    let wrong_value = (access_of(Painter::TYPE_INFO, "Stop").set_object)(
        &mut tree,
        painter,
        gradient,
        Precedence::Local,
    );
    let not_an_object = (access_of(Border::TYPE_INFO, "Padding").set_object)(
        &mut tree,
        border,
        another,
        Precedence::Local,
    );

    assert_eq!(
        wrong_value,
        Err(ValueError::WrongType {
            expected: "Stop",
            found: ANOTHER_OBJECT,
        })
    );
    assert_eq!(
        not_an_object,
        Err(ValueError::WrongType {
            expected: "Thickness",
            found: "an object",
        })
    );
    assert!(!tree.contains(gradient) && !tree.contains(another));
}

/// The function that adds a child to `type_info`'s collection content.
fn add_child_of(
    type_info: &'static TypeInfo,
) -> fn(&mut UiTree, NodeId, NodeId) -> Result<(), ValueError> {
    match type_info.content {
        Some(ContentInfo::Collection { add_child, .. }) => add_child,
        _ => panic!("a collection content"),
    }
}

/// A node id that was in `tree` and was freed.
fn stale(tree: &mut UiTree) -> NodeId {
    let id = stage(tree, Stop::TYPE_INFO);
    tree.free(id);
    id
}

// A value collection refuses a stale child or the owner itself without touching the tree, and a
// wrong owner after taking the staged child out, as `set_object` does.
#[test]
fn a_value_collection_refuses_a_bad_child() {
    for info in [Gradient::TYPE_INFO, SharedGradient::TYPE_INFO] {
        let mut tree = UiTree::new();
        let owner = stage(&mut tree, info);
        let painter = tree.alloc(Box::new(Painter::default()));
        let staged = stage(&mut tree, Stop::TYPE_INFO);
        let gone = stale(&mut tree);
        let add = add_child_of(info);

        assert_eq!(
            add(&mut tree, owner, gone),
            Err(ValueError::NotStaged(gone))
        );
        assert_eq!(
            add(&mut tree, owner, owner),
            Err(ValueError::NotStaged(owner))
        );
        assert!(tree.contains(owner), "the owner stays");
        assert_eq!(add(&mut tree, painter, staged), Err(ValueError::WrongNode));
        assert!(!tree.contains(staged), "the staged child was taken out");
    }
}

// `set_object` refuses a stale object whatever the property's type, without panicking.
#[test]
fn set_object_refuses_a_stale_object() {
    let mut tree = UiTree::new();
    let painter = tree.alloc(Box::new(Painter::default()));
    let border = tree.alloc(Box::new(Border::default()));
    let gone = stale(&mut tree);
    let refused = Err(ValueError::NotStaged(gone));

    assert_eq!(
        (access_of(Painter::TYPE_INFO, "Gradient").set_object)(
            &mut tree,
            painter,
            gone,
            Precedence::Local
        ),
        refused
    );
    assert_eq!(
        (access_of(Border::TYPE_INFO, "Padding").set_object)(
            &mut tree,
            border,
            gone,
            Precedence::Local
        ),
        refused
    );
}

// A wrong owner is refused after the staged object is taken out, so none is left behind.
#[test]
fn set_object_takes_the_object_on_a_wrong_owner() {
    let mut tree = UiTree::new();
    let border = tree.alloc(Box::new(Border::default()));
    let staged = stage(&mut tree, Gradient::TYPE_INFO);

    let refused = (access_of(Painter::TYPE_INFO, "Gradient").set_object)(
        &mut tree,
        border,
        staged,
        Precedence::Local,
    );

    assert_eq!(refused, Err(ValueError::WrongNode));
    assert!(!tree.contains(staged));
}

/// A node holding values in its content, as a grid holds its row definitions.
#[derive(Debug, UiType)]
struct Rack {
    #[ui(content)]
    stops: Vec<Stop>,
}

/// A node that shares its collection of stops.
#[derive(Debug, UiType)]
struct SharedRack {
    #[ui(content)]
    stops: std::sync::Arc<[Stop]>,
}

/// Two stops in descending order so sorting them would change the result.
fn ordered_stops() -> [Stop; 2] {
    [0.75, 0.25].map(|offset| Stop {
        offset,
        label: None,
    })
}

// The builder stores the stops in the order it receives them.
#[test]
fn a_node_builder_keeps_its_values_in_order() {
    let mut tree = UiTree::new();

    let rack = Rack::new().stops(ordered_stops()).build(&mut tree);

    assert_eq!(rack.get(&tree).stops, ordered_stops());
}

// A shared slice accepts an array of stops and keeps their order.
#[test]
fn a_node_builder_keeps_shared_values_in_order() {
    let mut tree = UiTree::new();

    let rack = SharedRack::new().stops(ordered_stops()).build(&mut tree);

    assert_eq!(&*rack.get(&tree).stops, &ordered_stops());
}

// A node's collection of values takes the staged child out on a wrong owner too.
#[test]
fn a_node_owner_of_values_takes_the_child_on_a_wrong_owner() {
    let mut tree = UiTree::new();
    let rack = tree.alloc(Box::new(Rack::default()));
    let painter = tree.alloc(Box::new(Painter::default()));
    let staged = stage(&mut tree, Stop::TYPE_INFO);
    let add = add_child_of(Rack::TYPE_INFO);

    assert_eq!(add(&mut tree, painter, staged), Err(ValueError::WrongNode));
    assert!(!tree.contains(staged), "the staged child was taken out");

    let staged = stage(&mut tree, Stop::TYPE_INFO);
    add(&mut tree, rack, staged).expect("a stop");
    assert_eq!(
        tree.get_as::<Rack>(rack).map(|rack| rack.stops.len()),
        Some(1)
    );
}

// Only a detached leaf is a staged value: the owner itself, a node with a parent and a node with
// children, in either tree, are refused with the tree untouched.
#[test]
fn a_live_node_is_not_staged() {
    let mut tree = UiTree::new();
    let painter = tree.alloc(Box::new(Painter::default()));
    let rack = tree.alloc(Box::new(Rack::default()));
    let linked = stage(&mut tree, Stop::TYPE_INFO);
    tree.link(TreeKind::Logical, rack, None, linked)
        .expect("a link");
    let gradient = stage(&mut tree, Gradient::TYPE_INFO);
    let template = stage(&mut tree, Stop::TYPE_INFO);
    let part = stage(&mut tree, Stop::TYPE_INFO);
    tree.link(TreeKind::Visual, template, None, part)
        .expect("a link");
    let set_stop = access_of(Painter::TYPE_INFO, "Stop").set_object;
    let set_gradient = access_of(Painter::TYPE_INFO, "Gradient").set_object;
    let add = add_child_of(Gradient::TYPE_INFO);

    assert_eq!(
        set_gradient(&mut tree, painter, painter, Precedence::Local),
        Err(ValueError::NotStaged(painter))
    );
    assert_eq!(
        set_gradient(&mut tree, painter, rack, Precedence::Local),
        Err(ValueError::NotStaged(rack))
    );
    for node in [linked, part, template] {
        assert_eq!(
            set_stop(&mut tree, painter, node, Precedence::Local),
            Err(ValueError::NotStaged(node))
        );
    }
    assert_eq!(
        add(&mut tree, gradient, linked),
        Err(ValueError::NotStaged(linked))
    );
    assert_eq!(
        add(&mut tree, gradient, rack),
        Err(ValueError::NotStaged(rack))
    );
    assert!(
        [painter, rack, linked, gradient, template, part]
            .iter()
            .all(|&id| tree.contains(id))
    );
    assert_eq!(tree.parent(TreeKind::Logical, linked), Some(rack));
    assert_eq!(tree.parent(TreeKind::Visual, part), Some(template));
}

// An optional property takes a staged value as `Some`, and a value's field thunk refuses a node of
// another type.
#[test]
fn an_optional_property_takes_a_staged_value() {
    let mut tree = UiTree::new();
    let painter = tree.alloc(Box::new(Painter::default()));
    let staged = stage(&mut tree, Stop::TYPE_INFO);
    (access_of(Stop::TYPE_INFO, "Offset").set_text)(&mut tree, staged, "0.25", Precedence::Local)
        .expect("a number");

    (access_of(Painter::TYPE_INFO, "Stop").set_object)(
        &mut tree,
        painter,
        staged,
        Precedence::Local,
    )
    .expect("a Stop");

    assert_eq!(
        tree.get_as::<Painter>(painter)
            .map(|painter| painter.stop.get().map(|stop| stop.offset)),
        Some(Some(0.25))
    );
    assert_eq!(
        (access_of(Stop::TYPE_INFO, "Offset").set_text)(&mut tree, painter, "1", Precedence::Local),
        Err(ValueError::WrongNode)
    );
}

#[derive(Debug, UiType)]
#[ui(unregistered)]
struct LocalType;

// A type can keep its descriptor without registering it for lookup.
#[test]
fn unregistered_type_keeps_its_descriptor() {
    let info = LocalType::TYPE_INFO;
    assert_eq!(info.rust_path, concat!(module_path!(), "::LocalType"));
    assert!(
        !artic_registry::UI_TYPES
            .iter()
            .any(|ty| ty.rust_path == info.rust_path)
    );
}
