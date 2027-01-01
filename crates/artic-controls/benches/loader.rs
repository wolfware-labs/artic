// What a UI language's runtime loader pays to write one property from text through the property's
// access: function pointers whose bodies parse the text and find the property on the node by its
// key. The `typed` side parses the same text and sets the field directly, so the gap is the lookup
// and the indirection. A compiled view pays neither, nor the parse: its values are Rust
// expressions written at build time. The access is resolved once, outside the timed loop.
//
// Finding a property by key visits every property the node holds, whatever the property's place,
// so the cost follows the node's property count: `Border.Padding` is a property of the type itself,
// `TextBlock.HorizontalAlignment` one of the layout group every control holds.
//
// `Border.IsEnabled` accepts `True` and `false` in turn and refuses `yes` in a separate case.
//
// Besides text, a property's access takes a node as the value (`set_node`) and a staged object
// (`set_object`), which a property not taken from objects takes out of the tree and refuses.
//
// An attached property's access writes the node's attached value of the owner's key, as
// `TextElement.FontSize` on a `Border`; the `typed` side calls the owner's setter, or clears the
// attached value's level directly.
//
// A whole view goes through `artic_view_loader::load`: the check, then each element created, its
// properties set through their access, its children added and its attached properties set. The
// `load` group times a valid view of a border, a stack panel and two text blocks, one holding
// text a `Run` wraps, the same view with the stack panel and both text blocks named, whose names
// are mapped to their nodes, the same view with two values its types refuse, whose errors are
// built, sorted, and whose nodes are all freed again, and a file the language reads no document
// from, whose two errors keep the language's order. Each run loads into a tree of its own.
//
// `build_into/later_copy_refused` frees two fresh copies when the third refuses a value.
//
// Compare against main as the core benches do:
//
//   cargo bench -p artic-controls --bench loader -- --save-baseline main
//   cargo bench -p artic-controls --bench loader -- --baseline main
//
// Each bench checks once, before it's timed, that both ways write the value they say they do.

#[path = "../tests/common/grid_rows.rs"]
mod grid_rows;

use artic_controls::{
    Border, Canvas, ColumnDefinitions, Dock, DockPanel, Grid, RowDefinition, RowDefinitions,
    StackPanel, TextBlock, TextElement, UniformGrid, UserControl, WrapPanel,
};
use artic_core::Written;
use artic_core::property::{Precedence, Property};
use artic_core::tree::{NodeId, UiTree};
use artic_diagnostics::{SourceId, SourceMap};
use artic_element::Child;
use artic_layout::HorizontalAlignment;
use artic_layout::geometry::Thickness;
use artic_macros::{UiType, ui_static};
use artic_registry::{
    ContentInfo, FromUiObject, PropertyAccess, Registry, StaticInfo, TypeInfo, UiType as _,
    ValueError,
};
use artic_render::{Brush, Color, GradientStop, LinearGradientBrush, SolidColorBrush};
use artic_view::document::{Document, Member, PropertyValue};
use artic_view::testing::{
    Built, Ticket, Unreadable, at, attached, children, code_type, content, element, name, property,
    property_elements, reported, span, text, unknown,
};
use artic_view_loader::{Checked, check, load};
use criterion::{BatchSize, BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use std::num::NonZeroUsize;

/// Two texts written in turn, so no write is skipped as setting the value already there.
const PADDINGS: [&str; 2] = ["4,8", "8,4"];
const BOOLS: [&str; 2] = ["True", "false"];
const ALIGNMENTS: [&str; 2] = ["Left", "Right"];
const COLORS: [&str; 2] = ["#3B82F6", "SteelBlue"];
const OPACITIES: [&str; 2] = ["0.5", "0.25"];
const FONT_SIZES: [&str; 2] = ["12", "16"];
/// Which of two child nodes each write sets, named as text so they go through `compare`.
const CHILDREN: [&str; 2] = ["first", "second"];

/// A value holding its stops in a `Vec`, a collection no brush uses: an app's own value type
/// can.
#[derive(Debug, Clone, PartialEq, Default, UiType)]
#[ui(value)]
struct Ramp {
    #[ui(content)]
    stops: Vec<GradientStop>,
}

/// A node whose ramp accepts an implicit collection of stops.
#[derive(Debug, UiType)]
struct Strip {
    #[ui]
    ramp: Property<Ramp>,
}

/// A node type with a property that holds a node, which no control has: a UI language sets it
/// from an element written inside.
#[derive(Debug, UiType)]
struct Holder {
    #[ui]
    child: Property<Option<NodeId>>,
}

/// The function that creates a node of `type_info` from its defaults.
fn constructor(type_info: &'static TypeInfo) -> fn(&mut UiTree) -> NodeId {
    type_info.new.expect("the type is created from its default")
}

/// The function that adds a child to `type_info`'s collection content.
fn add_child_of(
    type_info: &'static TypeInfo,
) -> fn(&mut UiTree, NodeId, NodeId) -> Result<(), ValueError> {
    let Some(ContentInfo::Collection { add_child, .. }) = type_info.content else {
        panic!("the type's content is a collection");
    };
    add_child
}

/// A tree holding one control created from its descriptor, and the control's node.
fn one(type_info: &'static TypeInfo) -> (UiTree, NodeId) {
    let mut tree = UiTree::new();
    let node = constructor(type_info)(&mut tree);
    (tree, node)
}

/// Times `access` and `typed` in one group named `name`, each writing the two `values` in turn.
fn compare<T: Copy>(
    c: &mut Criterion,
    name: &str,
    tree: &mut UiTree,
    values: [T; 2],
    mut access: impl FnMut(&mut UiTree, T),
    mut typed: impl FnMut(&mut UiTree, T),
) {
    let mut group = c.benchmark_group(name);
    let mut turn = 0;
    group.bench_function("access", |b| {
        b.iter(|| {
            turn ^= 1;
            access(tree, black_box(values[turn]));
        });
    });
    group.bench_function("typed", |b| {
        b.iter(|| {
            turn ^= 1;
            typed(tree, black_box(values[turn]));
        });
    });
    group.finish();
}

/// The loader's access to `property` of `type_info`, an own property or a group's.
fn access(type_info: &'static TypeInfo, property: &str) -> &'static PropertyAccess {
    let info = type_info
        .property(property)
        .expect("the property is registered")
        .info;
    info.access.expect("the access feature is on")
}

/// The loader's access to the attached property `name` that `owner` declares.
fn attached_access(owner: &'static TypeInfo, name: &str) -> &'static PropertyAccess {
    let info = owner
        .attached_property(name)
        .expect("the attached property is registered");
    info.access.expect("the access feature is on")
}

/// Compares an optional panel dimension written through registry access and through its field.
fn panel_property<P, T>(
    c: &mut Criterion,
    group: &str,
    name: &str,
    texts: [&str; 2],
    expected: [T; 2],
    field: impl Fn(&P) -> Property<Option<T>>,
) where
    P: artic_core::Object + artic_registry::UiType,
    T: Copy + PartialEq + std::fmt::Debug + std::str::FromStr + 'static,
    T::Err: std::fmt::Debug,
{
    let (mut tree, node) = one(P::TYPE_INFO);
    let access = access(P::TYPE_INFO, name);
    let dimension = |tree: &UiTree| field(tree.get_as::<P>(node).expect("a panel"));
    let loaded = |tree: &mut UiTree, text: &str| {
        (access.set_text)(tree, node, text, Precedence::Local).expect("a dimension");
    };
    let typed = |tree: &mut UiTree, text: &str| {
        dimension(tree).set_at(Precedence::Local, Some(text.parse().expect("a dimension")));
    };
    loaded(&mut tree, texts[1]);
    assert_eq!(dimension(&tree).get(), Some(expected[1]));
    typed(&mut tree, texts[0]);
    assert_eq!(dimension(&tree).get(), Some(expected[0]));
    compare(c, group, &mut tree, texts, loaded, typed);
}

/// The item's width accepts zero. Column counts must be positive.
fn panel_properties(c: &mut Criterion) {
    panel_property(
        c,
        "loader/wrap_item_width",
        "ItemWidth",
        ["0", "20.5"],
        [0.0, 20.5],
        |panel: &WrapPanel| panel.item_width,
    );
    panel_property(
        c,
        "loader/uniform_grid_columns",
        "Columns",
        ["2", "3"],
        [2, 3].map(|count| NonZeroUsize::new(count).expect("positive count")),
        |panel: &UniformGrid| panel.columns,
    );
}

/// A signed offset on a child, through the attached access and the owner's typed setter.
fn canvas_attached(c: &mut Criterion) {
    let texts = ["20", "-4.5"];
    let (mut tree, node) = one(Border::TYPE_INFO);
    let left = attached_access(Canvas::TYPE_INFO, "Left");
    let loaded = |tree: &mut UiTree, text: &str| {
        (left.set_text)(tree, node, text, Precedence::Local).expect("an offset");
    };
    let typed = |tree: &mut UiTree, text: &str| {
        Canvas::set_left(tree, node, Some(text.parse().expect("an offset")));
    };
    loaded(&mut tree, texts[0]);
    assert_eq!(Canvas::left(&tree, node), Some(20.0));
    typed(&mut tree, texts[1]);
    assert_eq!(Canvas::left(&tree, node), Some(-4.5));
    compare(c, "loader/canvas_attached", &mut tree, texts, loaded, typed);
}

/// An edge on a child, through the attached access and the owner's typed setter.
fn dock_attached(c: &mut Criterion) {
    let texts = ["Top", "Bottom"];
    let (mut tree, node) = one(Border::TYPE_INFO);
    let dock = attached_access(DockPanel::TYPE_INFO, "Dock");
    let loaded = |tree: &mut UiTree, text: &str| {
        (dock.set_text)(tree, node, text, Precedence::Local).expect("an edge");
    };
    let typed = |tree: &mut UiTree, text: &str| {
        DockPanel::set_dock(tree, node, text.parse().expect("an edge"));
    };
    loaded(&mut tree, texts[0]);
    assert_eq!(DockPanel::dock(&tree, node), Dock::Top);
    typed(&mut tree, texts[1]);
    assert_eq!(DockPanel::dock(&tree, node), Dock::Bottom);
    compare(c, "loader/dock_attached", &mut tree, texts, loaded, typed);
}

/// The same grid tracks through the registry and the typed parser.
fn grid_definitions(c: &mut Criterion) {
    let texts = ["40,Auto,*,2*", "Auto,2*,*,30"];
    let (mut tree, node) = one(Grid::TYPE_INFO);
    let columns = access(Grid::TYPE_INFO, "ColumnDefinitions");
    let loaded = |tree: &mut UiTree, text: &str| {
        (columns.set_text)(tree, node, text, Precedence::Local).expect("column definitions");
    };
    let property = |tree: &UiTree| {
        tree.get_as::<Grid>(node)
            .expect("a grid")
            .column_definitions
    };
    let typed = |tree: &mut UiTree, text: &str| {
        let value: ColumnDefinitions = text.parse().expect("columns");
        property(tree).set_at(Precedence::Local, value);
    };
    loaded(&mut tree, texts[0]);
    assert_eq!(property(&tree).get(), texts[0].parse().expect("columns"));
    typed(&mut tree, texts[1]);
    assert_eq!(property(&tree).get(), texts[1].parse().expect("columns"));
    compare(
        c,
        "loader/grid_definitions",
        &mut tree,
        texts,
        loaded,
        typed,
    );
}

/// Loads both forms of a row list at the limit and one row past it.
fn grid_rows_elements(c: &mut Criterion) {
    let mut sources = SourceMap::new();
    let file = sources.add("view.ui", "");
    let registry = Registry::from_link_time().expect("registered controls");
    let mut group = c.benchmark_group("loader/grid_rows_elements");
    for (name, form) in [
        ("implicit", grid_rows::Form::Implicit),
        ("explicit", grid_rows::Form::Explicit),
    ] {
        for (case, count) in [
            ("at_limit", Grid::MAX_TRACKS),
            ("refused", Grid::MAX_TRACKS + 1),
        ] {
            let language = Built(|file| grid_rows::document(file, form, count));
            let run = |mut tree: UiTree| {
                let result = load(
                    &mut tree,
                    &sources,
                    file,
                    black_box(&language),
                    &registry,
                    None,
                    usize::MAX,
                );
                (tree, result)
            };
            let (tree, result) = run(UiTree::new());
            if count == Grid::MAX_TRACKS {
                let root = result.expect("rows at the limit").root;
                let grid = tree.get_as::<Grid>(root).expect("a grid");
                assert_eq!(grid.row_definitions.get().items.len(), count);
                assert_eq!(tree.len(), 1);
            } else {
                let errors = result.expect_err("one row too many");
                assert_eq!(errors.len(), 1);
                let error = errors.iter().next().expect("a diagnostic");
                assert_eq!(error.span.start, grid_rows::row_start(Grid::MAX_TRACKS));
                assert_eq!(error.message, "`RowDefinitions` holds more than 1024 items");
                assert!(tree.is_empty());
            }
            group.bench_function(BenchmarkId::new(name, case), |b| {
                b.iter_batched(UiTree::new, run, BatchSize::LargeInput);
            });
        }
    }
    group.finish();
}

/// The smaller spacing for alternating item writes.
#[ui_static(expose)]
pub const SMALL: f32 = 4.0;

/// The larger spacing for alternating item writes.
#[ui_static(expose)]
pub const LARGE: f32 = 12.0;

/// Sets a panel's spacing from a resolved item or directly from its typed value.
fn static_property(c: &mut Criterion) {
    let registry = Registry::from_link_time().expect("unique item paths");
    let item = |path| registry.static_by_rust_path(path).expect("exposed item");
    let values = [
        (item(concat!(module_path!(), "::SMALL")), SMALL),
        (item(concat!(module_path!(), "::LARGE")), LARGE),
    ];
    let (mut tree, node) = one(StackPanel::TYPE_INFO);
    let spacing = access(StackPanel::TYPE_INFO, "Spacing");
    let loaded = |tree: &mut UiTree, (info, _): (&'static StaticInfo, f32)| {
        (spacing.set_static)(tree, node, info, Precedence::Local).expect("a spacing");
    };
    let typed = |tree: &mut UiTree, (_, value): (&'static StaticInfo, f32)| {
        tree.get_as::<StackPanel>(node)
            .expect("a panel")
            .spacing
            .set_at(Precedence::Local, value);
    };
    let read = |tree: &UiTree| tree.get_as::<StackPanel>(node).unwrap().spacing.get();
    loaded(&mut tree, values[1]);
    assert_eq!(read(&tree), LARGE);
    typed(&mut tree, values[0]);
    assert_eq!(read(&tree), SMALL);

    compare(c, "loader/static", &mut tree, values, loaded, typed);
}

/// `Border.Padding`, a property of the type itself.
fn own_property(c: &mut Criterion) {
    let (mut tree, node) = one(Border::TYPE_INFO);
    let padding = access(Border::TYPE_INFO, "Padding");
    let typed = |tree: &mut UiTree, text: &str| {
        let value: Thickness = text.parse().expect("a Thickness");
        tree.get_as::<Border>(node)
            .expect("a Border node")
            .padding
            .set_at(Precedence::Local, value);
    };
    (padding.set_text)(&mut tree, node, PADDINGS[0], Precedence::Local).expect("a Thickness");
    assert_eq!(
        tree.get_as::<Border>(node)
            .map(|border| border.padding.get()),
        Some(Thickness::new(4.0, 8.0, 4.0, 8.0))
    );
    typed(&mut tree, PADDINGS[1]);
    assert_eq!(
        tree.get_as::<Border>(node)
            .map(|border| border.padding.get()),
        Some(Thickness::new(8.0, 4.0, 8.0, 4.0))
    );

    let loaded = |tree: &mut UiTree, text: &str| {
        (padding.set_text)(tree, node, text, Precedence::Local).expect("a Thickness");
    };
    compare(c, "loader/own_property", &mut tree, PADDINGS, loaded, typed);
}

/// Both ways of setting IsEnabled parse the same two words in turn.
fn bool_property(c: &mut Criterion) {
    let (mut tree, node) = one(Border::TYPE_INFO);
    let is_enabled = access(Border::TYPE_INFO, "IsEnabled");
    let loaded = |tree: &mut UiTree, text: &str| {
        (is_enabled.set_text)(tree, node, text, Precedence::Local).expect("a bool");
    };
    let typed = |tree: &mut UiTree, text: &str| {
        let value = <bool as Written>::from_text(text).expect("a bool");
        tree.get_as::<Border>(node)
            .expect("a Border node")
            .interaction
            .is_enabled
            .set_at(Precedence::Local, value);
    };
    let read = |tree: &UiTree| {
        let border = tree.get_as::<Border>(node).expect("a Border node");
        let enabled = &border.interaction.is_enabled;
        (enabled.get(), enabled.effective_source())
    };
    loaded(&mut tree, BOOLS[0]);
    assert_eq!(read(&tree), (true, Precedence::Local));
    typed(&mut tree, BOOLS[1]);
    assert_eq!(read(&tree), (false, Precedence::Local));

    compare(c, "loader/bool_property", &mut tree, BOOLS, loaded, typed);
}

/// A refused word builds the error and leaves IsEnabled at its default.
fn bool_refused(c: &mut Criterion) {
    let (mut tree, node) = one(Border::TYPE_INFO);
    let is_enabled = access(Border::TYPE_INFO, "IsEnabled");
    let set =
        |tree: &mut UiTree, text: &str| (is_enabled.set_text)(tree, node, text, Precedence::Local);
    assert!(matches!(
        set(&mut tree, "yes"),
        Err(ValueError::Parse { .. })
    ));
    let border = tree.get_as::<Border>(node).expect("a Border node");
    assert!(border.interaction.is_enabled.get());
    assert_eq!(
        border.interaction.is_enabled.effective_source(),
        Precedence::Default
    );

    c.bench_function("loader/bool_refused", |b| {
        b.iter(|| set(&mut tree, black_box("yes")));
    });
}

/// `TextBlock.HorizontalAlignment`, a property of the layout group every control holds.
fn group_property(c: &mut Criterion) {
    let (mut tree, node) = one(TextBlock::TYPE_INFO);
    let alignment = access(TextBlock::TYPE_INFO, "HorizontalAlignment");
    let typed = |tree: &mut UiTree, text: &str| {
        let value: HorizontalAlignment = text.parse().expect("an alignment");
        tree.get_as::<TextBlock>(node)
            .expect("a TextBlock node")
            .layout
            .horizontal_alignment
            .set_at(Precedence::Local, value);
    };
    let read = |tree: &UiTree| {
        tree.get_as::<TextBlock>(node)
            .map(|block| block.layout.horizontal_alignment.get())
    };
    (alignment.set_text)(&mut tree, node, ALIGNMENTS[0], Precedence::Local).expect("an alignment");
    assert_eq!(read(&tree), Some(HorizontalAlignment::Left));
    typed(&mut tree, ALIGNMENTS[1]);
    assert_eq!(read(&tree), Some(HorizontalAlignment::Right));

    let loaded = |tree: &mut UiTree, text: &str| {
        (alignment.set_text)(tree, node, text, Precedence::Local).expect("an alignment");
    };
    compare(
        c,
        "loader/group_property",
        &mut tree,
        ALIGNMENTS,
        loaded,
        typed,
    );
}

/// `Border.Background` from a brush written as an element: the brush is staged in the tree, its
/// color set from text, and the staged brush moved into the property.
fn object_property(c: &mut Criterion) {
    let (mut tree, node) = one(Border::TYPE_INFO);
    let new_brush = constructor(SolidColorBrush::TYPE_INFO);
    let color = access(SolidColorBrush::TYPE_INFO, "Color");
    let background = access(Border::TYPE_INFO, "Background");
    let staged = |tree: &mut UiTree, text: &str| {
        let brush = new_brush(tree);
        (color.set_text)(tree, brush, text, Precedence::Local).expect("a color");
        (background.set_object)(tree, node, brush, Precedence::Local).expect("a brush");
    };
    let typed = |tree: &mut UiTree, text: &str| {
        let value: Color = text.parse().expect("a color");
        tree.get_as::<Border>(node)
            .expect("a Border node")
            .background
            .set_at(
                Precedence::Local,
                Some(Brush::from(SolidColorBrush::new(value))),
            );
    };
    let read = |tree: &UiTree| {
        tree.get_as::<Border>(node)
            .and_then(|border| border.background.get())
    };
    staged(&mut tree, COLORS[0]);
    assert_eq!(read(&tree), Some(Brush::from(Color::rgb(0x3B, 0x82, 0xF6))));
    typed(&mut tree, COLORS[1]);
    assert_eq!(read(&tree), Some(Brush::from(Color::STEEL_BLUE)));

    compare(
        c,
        "loader/object_property",
        &mut tree,
        COLORS,
        staged,
        typed,
    );
}

/// `Border.Background` from a gradient written as an element with two stops: each stop is staged,
/// given its offset and color from text, and taken into the gradient's stops, which grow by one for
/// each; then the staged gradient is moved into the property.
fn gradient_property(c: &mut Criterion) {
    let (mut tree, node) = one(Border::TYPE_INFO);
    let new_gradient = constructor(LinearGradientBrush::TYPE_INFO);
    let new_stop = constructor(GradientStop::TYPE_INFO);
    let add_child = add_child_of(LinearGradientBrush::TYPE_INFO);
    let offset = access(GradientStop::TYPE_INFO, "Offset");
    let color = access(GradientStop::TYPE_INFO, "Color");
    let background = access(Border::TYPE_INFO, "Background");
    let staged = |tree: &mut UiTree, text: &str| {
        let gradient = new_gradient(tree);
        for (at, stop_color) in [("0", "White"), ("1", text)] {
            let stop = new_stop(tree);
            (offset.set_text)(tree, stop, at, Precedence::Local).expect("a number");
            (color.set_text)(tree, stop, stop_color, Precedence::Local).expect("a color");
            add_child(tree, gradient, stop).expect("a stop");
        }
        (background.set_object)(tree, node, gradient, Precedence::Local).expect("a brush");
    };
    let typed = |tree: &mut UiTree, text: &str| {
        let stop = |at: &str, stop_color: &str| {
            GradientStop::new(
                at.parse().expect("a number"),
                stop_color.parse().expect("a color"),
            )
        };
        let gradient = LinearGradientBrush {
            stops: [stop("0", "White"), stop("1", text)].into(),
            ..LinearGradientBrush::default()
        };
        tree.get_as::<Border>(node)
            .expect("a Border node")
            .background
            .set_at(Precedence::Local, Some(Brush::from(gradient)));
    };
    let read = |tree: &UiTree| {
        tree.get_as::<Border>(node)
            .and_then(|border| border.background.get())
    };
    let expected = |end: Color| {
        Brush::from(LinearGradientBrush {
            stops: [
                GradientStop::new(0.0, Color::WHITE),
                GradientStop::new(1.0, end),
            ]
            .into(),
            ..LinearGradientBrush::default()
        })
    };
    staged(&mut tree, COLORS[0]);
    assert_eq!(read(&tree), Some(expected(Color::rgb(0x3B, 0x82, 0xF6))));
    typed(&mut tree, COLORS[1]);
    assert_eq!(read(&tree), Some(expected(Color::STEEL_BLUE)));

    compare(
        c,
        "loader/gradient_property",
        &mut tree,
        COLORS,
        staged,
        typed,
    );
}

/// A `Vec` of values filled from staged stops: two stops staged, each given its color from text
/// and taken into the ramp, which is then taken out of the tree as a `Ramp`.
fn value_collection(c: &mut Criterion) {
    let mut tree = UiTree::new();
    let new_ramp = constructor(Ramp::TYPE_INFO);
    let new_stop = constructor(GradientStop::TYPE_INFO);
    let add_child = add_child_of(Ramp::TYPE_INFO);
    let color = access(GradientStop::TYPE_INFO, "Color");
    let staged = |tree: &mut UiTree, text: &str| -> Ramp {
        let ramp = new_ramp(tree);
        for stop_color in ["White", text] {
            let stop = new_stop(tree);
            (color.set_text)(tree, stop, stop_color, Precedence::Local).expect("a color");
            add_child(tree, ramp, stop).expect("a stop");
        }
        Ramp::from_object(tree, ramp).expect("a Ramp")
    };
    let typed = |text: &str| Ramp {
        stops: ["White", text]
            .map(|stop_color| GradientStop {
                color: stop_color.parse().expect("a color"),
                ..GradientStop::default()
            })
            .into(),
    };
    assert_eq!(staged(&mut tree, COLORS[0]), typed(COLORS[0]));

    compare(
        c,
        "loader/value_collection",
        &mut tree,
        COLORS,
        |tree, text| {
            black_box(staged(tree, text));
        },
        |_, text| {
            black_box(typed(text));
        },
    );
}

/// Refuses a batch over the cap or restores the existing row after a stale id.
fn add_children_refused(c: &mut Criterion) {
    let Some(ContentInfo::Collection { add_children, .. }) = RowDefinitions::TYPE_INFO.content
    else {
        panic!("the collection holds rows");
    };
    let (mut tree, owner) = one(RowDefinitions::TYPE_INFO);
    let rows = (0..=Grid::MAX_TRACKS)
        .map(|_| tree.alloc(Box::new(RowDefinition::default())))
        .collect::<Vec<_>>();
    assert_eq!(
        add_children(&mut tree, owner, &rows),
        Err(ValueError::TooManyItems {
            max: Grid::MAX_TRACKS
        })
    );
    assert!(rows.iter().all(|&row| tree.contains(row)));
    assert!(
        tree.get_as::<RowDefinitions>(owner)
            .unwrap()
            .items
            .is_empty()
    );
    c.bench_function("loader/add_children_refused", |b| {
        b.iter(|| add_children(black_box(&mut tree), owner, black_box(&rows)));
    });

    let mut tree = UiTree::new();
    let existing: RowDefinitions = "Auto".parse().expect("one auto row");
    let owner = tree.alloc(Box::new(existing.clone()));
    let rows = [(); 2].map(|()| tree.alloc(Box::new(RowDefinition::default())));
    tree.free(rows[1]);
    assert_eq!(
        add_children(&mut tree, owner, &rows),
        Err(ValueError::NotStaged(rows[1]))
    );
    assert_eq!(tree.get_as::<RowDefinitions>(owner), Some(&existing));
    assert!(tree.contains(rows[0]));
    c.bench_function("loader/add_children_stale", |b| {
        b.iter(|| add_children(black_box(&mut tree), owner, black_box(&rows)));
    });
}

/// Fills a vector from a batch of staged stops, including the move out of the tree.
fn vec_add_children(c: &mut Criterion) {
    let Some(ContentInfo::Collection { add_children, .. }) = Ramp::TYPE_INFO.content else {
        panic!("the ramp holds stops");
    };
    let mut group = c.benchmark_group("loader");
    for count in [1_024, 65_536] {
        let offset = |index: usize| index as f32 / count as f32;
        let stage = || {
            let (mut tree, ramp) = one(Ramp::TYPE_INFO);
            let stops = (0..count)
                .map(|index| {
                    let stop = GradientStop {
                        offset: offset(index),
                        ..GradientStop::default()
                    };
                    tree.alloc(Box::new(stop))
                })
                .collect::<Vec<_>>();
            (tree, ramp, stops)
        };
        let fill = |(mut tree, ramp, stops): (UiTree, NodeId, Vec<NodeId>)| {
            add_children(&mut tree, ramp, &stops).expect("a batch of stops");
            let value = Ramp::from_object(&mut tree, ramp).expect("a ramp");
            (tree, value, stops)
        };
        let (tree, ramp, _) = fill(stage());
        assert!(tree.is_empty());
        assert_eq!(ramp.stops.len(), count);
        for (index, stop) in ramp.stops.iter().enumerate() {
            assert_eq!(stop.offset, offset(index));
        }
        group.bench_function(BenchmarkId::new("vec_add_children", count), |b| {
            b.iter_batched(stage, fill, BatchSize::LargeInput);
        });
    }
    group.finish();
}

/// Loads an implicit ramp or reports the one element that prevents loading the strip.
fn value_elements(c: &mut Criterion) {
    let mut sources = SourceMap::new();
    let file = sources.add("strip.view", "");
    let registry = Registry::from_types(&[]).expect("no types, no duplicates");
    let stop = |at, offset| {
        element(
            file,
            GradientStop::TYPE_INFO,
            at,
            vec![property(file, "Offset", at + 2, offset)],
        )
    };
    let ramp = |at| element(file, Ramp::TYPE_INFO, at, vec![]);
    let values = |items| property_elements(file, "Ramp", 10, items);
    let mut font_size = attached(file, TextElement::TYPE_INFO, "FontSize", 10, "16");
    let Member::Attached { value, .. } = &mut font_size else {
        panic!("an attached property")
    };
    *value = Ok(PropertyValue::Elements {
        elements: vec![stop(20, "0.25")],
        span: span(file, 11, 12),
    });

    let mut group = c.benchmark_group("loader");
    for (case, member, error) in [
        (
            "implicit",
            values(vec![stop(20, "0.25"), stop(30, "0.75")]),
            None,
        ),
        (
            "mixed",
            values(vec![stop(20, "0.25"), ramp(30)]),
            Some("`Ramp` takes `GradientStop`, not `Ramp`"),
        ),
        (
            "unresolved_after_value",
            values(vec![ramp(20), unknown(file, 30, vec![])]),
            Some("no type `Gauge`"),
        ),
        (
            "attached_elements",
            font_size,
            Some("`TextElement.FontSize` is set from text, not an element"),
        ),
    ] {
        let language = Built(|file| Document {
            root: element(file, Strip::TYPE_INFO, 0, vec![member.clone()]),
        });
        let mut tree = UiTree::new();
        let result = load(
            &mut tree,
            &sources,
            file,
            &language,
            &registry,
            None,
            usize::MAX,
        );
        if let Some(expected) = error {
            let errors = result.expect_err(case);
            let messages: Vec<_> = errors.iter().map(|error| error.message.as_str()).collect();
            assert_eq!(messages, [expected], "{case}");
            assert!(tree.is_empty());
        } else {
            let root = result.expect(case).root;
            let ramp = tree.get_as::<Strip>(root).expect("a strip").ramp.get();
            let offsets: Vec<_> = ramp.stops.iter().map(|stop| stop.offset).collect();
            assert_eq!(offsets, [0.25, 0.75]);
            assert_eq!(tree.len(), 1);
        }
        group.bench_function(BenchmarkId::new("value_elements", case), |b| {
            b.iter(|| {
                load(
                    &mut UiTree::new(),
                    &sources,
                    file,
                    black_box(&language),
                    &registry,
                    None,
                    usize::MAX,
                )
            });
        });
    }
    group.finish();
}

/// A gradient's `Opacity` set from text and cleared again on the staged gradient: clearing a
/// value's field resets it to the field's value in the type's default.
fn value_field_clear(c: &mut Criterion) {
    let (mut tree, gradient) = one(LinearGradientBrush::TYPE_INFO);
    let opacity = access(LinearGradientBrush::TYPE_INFO, "Opacity");
    let read = |tree: &UiTree| {
        tree.get_as::<LinearGradientBrush>(gradient)
            .map(|brush| brush.opacity)
    };
    let loaded = |tree: &mut UiTree, text: &str| {
        (opacity.set_text)(tree, gradient, text, Precedence::Local).expect("a number");
        (opacity.clear)(tree, gradient, Precedence::Local).expect("a gradient");
    };
    let typed = |tree: &mut UiTree, text: &str| {
        let brush = tree
            .get_as_mut::<LinearGradientBrush>(gradient)
            .expect("a LinearGradientBrush node");
        brush.opacity = text.parse().expect("a number");
        brush.opacity = LinearGradientBrush::default().opacity;
    };
    (opacity.set_text)(&mut tree, gradient, OPACITIES[0], Precedence::Local).expect("a number");
    assert_eq!(read(&tree), Some(0.5));
    loaded(&mut tree, OPACITIES[1]);
    assert_eq!(read(&tree), Some(1.0));
    typed(&mut tree, OPACITIES[0]);
    assert_eq!(read(&tree), Some(1.0));

    compare(
        c,
        "loader/value_field_clear",
        &mut tree,
        OPACITIES,
        loaded,
        typed,
    );
}

/// `Holder.Child` set to a node: the loader's `set_node` against setting the property directly.
fn node_property(c: &mut Criterion) {
    let (mut tree, node) = one(Holder::TYPE_INFO);
    let children = [
        tree.alloc(Box::new(Holder::default())),
        tree.alloc(Box::new(Holder::default())),
    ];
    let pick = move |text: &str| children[usize::from(text == CHILDREN[1])];
    let child = access(Holder::TYPE_INFO, "Child");
    let read = |tree: &UiTree| {
        tree.get_as::<Holder>(node)
            .and_then(|holder| holder.child.get())
    };
    let loaded = |tree: &mut UiTree, text: &str| {
        (child.set_node)(tree, node, pick(text), Precedence::Local).expect("a node property");
    };
    let typed = |tree: &mut UiTree, text: &str| {
        tree.get_as::<Holder>(node)
            .expect("a Holder node")
            .child
            .set_at(Precedence::Local, Some(pick(text)));
    };
    loaded(&mut tree, CHILDREN[0]);
    assert_eq!(read(&tree), Some(children[0]));
    typed(&mut tree, CHILDREN[1]);
    assert_eq!(read(&tree), Some(children[1]));

    compare(
        c,
        "loader/node_property",
        &mut tree,
        CHILDREN,
        loaded,
        typed,
    );
}

/// `Border.Padding` given a staged `Ramp`: a property not taken from objects takes the staged
/// object out of the tree and refuses it. The `typed` side stages the ramp and takes it out, so the
/// gap is the access's check and its error.
fn refused_object(c: &mut Criterion) {
    let (mut tree, node) = one(Border::TYPE_INFO);
    let new_ramp = constructor(Ramp::TYPE_INFO);
    let padding = access(Border::TYPE_INFO, "Padding");
    let loaded = |tree: &mut UiTree, _: &str| {
        let ramp = new_ramp(tree);
        let refused = (padding.set_object)(tree, node, ramp, Precedence::Local);
        black_box(refused).expect_err("a Thickness isn't taken from an object");
    };
    let typed = |tree: &mut UiTree, _: &str| {
        let ramp = new_ramp(tree);
        black_box(tree.take(ramp));
    };
    let staged = new_ramp(&mut tree);
    assert_eq!(
        (padding.set_object)(&mut tree, node, staged, Precedence::Local),
        Err(ValueError::WrongType {
            expected: "Thickness",
            found: "an object",
        })
    );
    assert!(
        !tree.contains(staged),
        "the refused object is taken out of the tree"
    );

    compare(
        c,
        "loader/refused_object",
        &mut tree,
        PADDINGS,
        loaded,
        typed,
    );
}

/// `TextElement.FontSize` on a `Border`, which holds it as an attached value: the access against
/// the owner's typed setter, once the value exists.
fn attached_property(c: &mut Criterion) {
    let (mut tree, node) = one(Border::TYPE_INFO);
    let font_size = attached_access(TextElement::TYPE_INFO, "FontSize");
    let typed = |tree: &mut UiTree, text: &str| {
        let value: f32 = text.parse().expect("a number");
        TextElement::set_font_size(tree, node, value);
    };
    (font_size.set_text)(&mut tree, node, FONT_SIZES[0], Precedence::Local).expect("a number");
    assert_eq!(TextElement::font_size(&tree, node), 12.0);
    typed(&mut tree, FONT_SIZES[1]);
    assert_eq!(TextElement::font_size(&tree, node), 16.0);

    let loaded = |tree: &mut UiTree, text: &str| {
        (font_size.set_text)(tree, node, text, Precedence::Local).expect("a number");
    };
    compare(
        c,
        "loader/attached_property",
        &mut tree,
        FONT_SIZES,
        loaded,
        typed,
    );
}

/// `TextElement.FontSize` set from text and cleared again on a `Border` that holds it: the
/// access's clear finds the attached value by its key, against clearing the typed property.
fn attached_property_clear(c: &mut Criterion) {
    let (mut tree, node) = one(Border::TYPE_INFO);
    let font_size = attached_access(TextElement::TYPE_INFO, "FontSize");
    let loaded = |tree: &mut UiTree, text: &str| {
        (font_size.set_text)(tree, node, text, Precedence::Local).expect("a number");
        (font_size.clear)(tree, node, Precedence::Local).expect("a live node");
    };
    let typed = |tree: &mut UiTree, text: &str| {
        let property = tree.attached_property(node, TextElement::FONT_SIZE);
        property.set_at(Precedence::Local, text.parse().expect("a number"));
        property.clear(Precedence::Local);
    };
    (font_size.set_text)(&mut tree, node, FONT_SIZES[0], Precedence::Local).expect("a number");
    assert_eq!(TextElement::font_size(&tree, node), 12.0);
    loaded(&mut tree, FONT_SIZES[1]);
    assert_eq!(TextElement::font_size(&tree, node), 14.0);
    typed(&mut tree, FONT_SIZES[0]);
    assert_eq!(TextElement::font_size(&tree, node), 14.0);

    compare(
        c,
        "loader/attached_property_clear",
        &mut tree,
        FONT_SIZES,
        loaded,
        typed,
    );
}

/// A border padded `padding` around a stack panel of two text blocks: one with its `Text` set,
/// and one holding text a `Run` wraps, with its `TextElement.FontSize` set to `font_size`. When
/// `named`, the stack panel is named `items` and the blocks `hello` and `world`.
fn view(file: SourceId, padding: &str, font_size: &str, named: bool) -> Document {
    let with_name = |at: usize, text: &str, mut members: Vec<Member>| {
        if named {
            members.push(name(file, text, at));
        }
        members
    };
    let blocks = vec![
        element(
            file,
            TextBlock::TYPE_INFO,
            30,
            with_name(33, "hello", vec![property(file, "Text", 31, "Hello")]),
        ),
        element(
            file,
            TextBlock::TYPE_INFO,
            40,
            with_name(
                46,
                "world",
                vec![
                    attached(file, TextElement::TYPE_INFO, "FontSize", 41, font_size),
                    content(file, 43, vec![text(file, "world", 44)]),
                ],
            ),
        ),
    ];
    let stack = element(
        file,
        StackPanel::TYPE_INFO,
        20,
        with_name(23, "items", vec![children(file, 22, blocks)]),
    );
    Document {
        root: element(
            file,
            Border::TYPE_INFO,
            0,
            vec![
                property(file, "Padding", 1, padding),
                children(file, 10, vec![stack]),
            ],
        ),
    }
}

/// A view loaded into a fresh tree, valid, with names and with two refused values, and a file
/// read as no document.
fn load_view(c: &mut Criterion) {
    let mut sources = SourceMap::new();
    let file = sources.add("view.view", "");
    let registry = Registry::from_types(&[]).expect("no types, no duplicates");
    let valid = Built(|file| view(file, "4,8", "16", false));
    let named = Built(|file| view(file, "4,8", "16", true));
    let refused = Built(|file| view(file, "wide", "big", false));

    let mut tree = UiTree::new();
    let root = load(
        &mut tree,
        &sources,
        file,
        &valid,
        &registry,
        None,
        usize::MAX,
    )
    .expect("a valid view")
    .root;
    assert_eq!(
        tree.get_as::<Border>(root)
            .map(|border| border.padding.get()),
        Some(Thickness::new(4.0, 8.0, 4.0, 8.0))
    );
    assert_eq!(tree.len(), 5);
    let mut tree = UiTree::new();
    let loaded = load(
        &mut tree,
        &sources,
        file,
        &named,
        &registry,
        None,
        usize::MAX,
    )
    .expect("a valid view");
    let names: Vec<(&str, bool)> = loaded
        .names
        .iter()
        .map(|(name, node)| (name, tree.get_as::<TextBlock>(node).is_some()))
        .collect();
    assert_eq!(names, [("hello", true), ("world", true), ("items", false)]);
    assert!(
        loaded
            .names
            .get("items")
            .and_then(|node| tree.get_as::<StackPanel>(node))
            .is_some()
    );
    let mut tree = UiTree::new();
    let diagnostics = load(
        &mut tree,
        &sources,
        file,
        &refused,
        &registry,
        None,
        usize::MAX,
    )
    .expect_err("two refused values");
    assert_eq!(diagnostics.len(), 2);
    assert!(tree.is_empty());
    let diagnostics = load(
        &mut tree,
        &sources,
        file,
        &Unreadable,
        &registry,
        None,
        usize::MAX,
    )
    .expect_err("no document");
    let starts: Vec<usize> = diagnostics
        .iter()
        .map(|diagnostic| diagnostic.span.start)
        .collect();
    assert_eq!(starts, [4, 0]);
    assert!(tree.is_empty());

    let mut group = c.benchmark_group("load");
    group.bench_function("valid", |b| {
        b.iter_batched(
            UiTree::new,
            |mut tree| {
                black_box(load(
                    &mut tree,
                    &sources,
                    file,
                    black_box(&valid),
                    &registry,
                    None,
                    usize::MAX,
                ))
                .expect("a valid view");
                tree
            },
            BatchSize::SmallInput,
        );
    });
    group.bench_function("names", |b| {
        b.iter_batched(
            UiTree::new,
            |mut tree| {
                black_box(load(
                    &mut tree,
                    &sources,
                    file,
                    black_box(&named),
                    &registry,
                    None,
                    usize::MAX,
                ))
                .expect("a valid view");
                tree
            },
            BatchSize::SmallInput,
        );
    });
    group.bench_function("conversion_error", |b| {
        b.iter_batched(
            UiTree::new,
            |mut tree| {
                black_box(load(
                    &mut tree,
                    &sources,
                    file,
                    black_box(&refused),
                    &registry,
                    None,
                    usize::MAX,
                ))
                .expect_err("two refused values");
                tree
            },
            BatchSize::SmallInput,
        );
    });
    group.bench_function("unreadable", |b| {
        b.iter_batched(
            UiTree::new,
            |mut tree| {
                black_box(load(
                    &mut tree,
                    &sources,
                    file,
                    black_box(&Unreadable),
                    &registry,
                    None,
                    usize::MAX,
                ))
                .expect_err("no document");
                tree
            },
            BatchSize::SmallInput,
        );
    });
    group.finish();
}

/// A child whose property spends one ticket each time the loader sets it.
#[derive(Debug, UiType)]
struct Admission {
    #[ui]
    ticket: Property<Ticket>,
}

/// The view has no named fields.
mod form_view {
    use artic_core::tree::{NodeId, UiTree};
    use artic_registry::ViewError;

    /// The empty set of named nodes.
    #[derive(Debug, Clone, Copy)]
    pub struct View;

    impl View {
        /// Builds a view that needs no lookups.
        pub fn from_nodes(
            _tree: &UiTree,
            _lookup: &dyn Fn(&str) -> Option<NodeId>,
        ) -> Result<Self, Vec<ViewError>> {
            Ok(Self)
        }
    }
}

/// The code type of a form holding one admission.
#[derive(Debug, UiType)]
#[ui(view = form_view)]
struct Form {
    #[ui(required)]
    ui: form_view::View,
    #[ui(content)]
    child: Child,
}

/// Building three copies with two tickets frees the first two copies on the third refusal.
fn later_copy_refused(c: &mut Criterion) {
    let mut sources = SourceMap::new();
    let file = sources.add("form.view", "");
    let registry = Registry::from_types(&[Form::TYPE_INFO]).expect("one code type");
    let form = Built(|file| {
        let admission = element(
            file,
            Admission::TYPE_INFO,
            10,
            vec![property(file, "Ticket", 11, "one")],
        );
        Document {
            root: element(
                file,
                UserControl::TYPE_INFO,
                0,
                vec![
                    code_type(file, Form::TYPE_INFO.rust_path, 1),
                    children(file, 5, vec![admission]),
                ],
            ),
        }
    });
    let mut tree = UiTree::new();
    let targets = [(); 3].map(|_| tree.alloc(Box::new(Form::new(form_view::View))));
    let prepare = || check(&sources, file, &form, &registry, usize::MAX);
    let build = |tree: &mut UiTree, checked: Checked<'_>| {
        Ticket::reset(2);
        checked.build_into(tree, &targets, Form::TYPE_INFO)
    };
    let nodes = tree.len();
    let errors = build(&mut tree, prepare()).expect_err("the third copy has no ticket");
    assert_eq!(reported(&errors), [at("no tickets left", 12)]);
    assert_eq!(tree.len(), nodes);

    c.bench_function("build_into/later_copy_refused", |b| {
        b.iter_batched(
            prepare,
            |checked| build(&mut tree, checked),
            BatchSize::SmallInput,
        );
    });
    Ticket::reset(usize::MAX);
}

criterion_group!(
    benches,
    static_property,
    own_property,
    bool_property,
    bool_refused,
    grid_definitions,
    grid_rows_elements,
    group_property,
    object_property,
    gradient_property,
    value_collection,
    vec_add_children,
    add_children_refused,
    value_elements,
    value_field_clear,
    node_property,
    refused_object,
    panel_properties,
    canvas_attached,
    dock_attached,
    attached_property,
    attached_property_clear,
    load_view,
    later_copy_refused
);
criterion_main!(benches);
