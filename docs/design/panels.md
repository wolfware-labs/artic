# Design: panels

Issue: #44. Builds on: layout (#41), [elements](element.md) (#42), [layout tests](layout-tests.md) (#56), `UiEnum` (#19), [golden images](golden-images.md) (#38). Unblocks: `Grid` (#67), `DockPanel` (#68), `WrapPanel` and `UniformGrid` (#69), `Canvas` (#70), the accesskit adapter (#54), #49.

`StackPanel` is the first layout container: it holds children and lines them up in a row or a column, with a background drawn under them. Building it the way the rest of the panels will be built needs a few changes underneath first: how `#[element]` and `#[derive(UiType)]` share work, where a type's content is declared, what the property groups are called, how layout treats `Collapsed`, and where children live.

```rust,ignore
#[element]
#[derive(Debug)]
pub struct StackPanel {
    #[ui(flatten)] pub panel: Panel,
    #[ui(content)] pub children: Children,
    #[ui(affects = layout)] pub orientation: Property<Orientation>,
    #[ui(affects = layout)] pub spacing: Property<f32>,
}

impl ElementImpl for StackPanel {
    fn measure_override(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size { /* section 5 */ }
    fn arrange_override(&self, cx: &mut ArrangeCx<'_>, size: Size) { /* section 5 */ }
    fn render(&self, cx: &mut RenderCx<'_>, scene: &mut SceneBuilder) {
        self.panel.render(cx, scene);
    }
}
```

Shared behavior is composed explicitly. A property group holds data and methods, and a control calls the methods it uses from its `ElementImpl` hooks. Nothing runs because a field's type says so, so a control's hooks show everything it does. Groups that hook into the element by themselves were considered and rejected: they behave like base classes, their hooks need an order, and the four built-in groups depend on each other's fields (`hit_test` reads `visibility`), which would turn into coupling between hooks.

## 1. Building controls

### `#[element]` and `#[derive(UiType)]`

`#[element]` adds `#[derive(UiType)]` to the struct it rewrites, instead of calling the derive's functions itself. It keeps the work that makes a struct an element: it rejects generic and tuple structs, a written `derive(UiType)` or `derive(Default)` and the reserved field names; adds the four group fields; implements `HasState` for `#[element(state)]` fields; and writes `Layoutable`, `Element` and `element_type!`. It strips only its own `#[element(...)]` attributes and leaves `#[ui(...)]` to the derive. A control crate may depend on `artic-element` alone, which isn't one of `UiType`'s candidate crates, so `#[element]` passes on the crate it resolved, as it does today: it adds `#[ui(crate = …)]` naming that crate, unless the struct already sets `crate`, and the derive reaches the registry through that crate's `__private`. For the same reason the derive is named by its full path, `#[derive(<crate>::__private::UiType)]`: `artic-element` and the `artic` facade re-export the derive macro in `__private` beside the trait of the same name (a macro and a trait live in different namespaces, as serde's `Serialize` does), so the control crate needs no `artic-macros` dependency or import.

### Overriding defaults

A property's default is set where it's declared, with `#[ui(default = value)]`. A type that changes the default of a property it doesn't declare, one from a flattened group, says so with a flag on the struct and implements `OverrideDefaults`, a trait in `artic-registry`:

```rust,ignore
#[element]
#[derive(Debug)]
#[ui(override_defaults)]
pub struct Button { /* … */ }

impl OverrideDefaults for Button {
    fn override_defaults(&self) {
        self.interaction.focusable.set_default(true);
        self.interaction.cursor.set_default(Cursor::Hand);
    }
}
```

With the flag, the derive's `Default` builds every field and then calls `<Self as OverrideDefaults>::override_defaults(&value)`; without it, `Default` builds the fields and stops. The flag is needed because a derive sees only its struct, never an `impl` block, so the struct has to say that the impl exists. The flag is named after its trait so the one leads to the other, and isn't called `defaults`, which would sit one letter from the field-level `default = …` and read like serde's `#[serde(default)]`.

Elements use the same flag and trait as any other type, so `ElementImpl::defaults` is removed and `#[element]` has nothing to do with defaults. A struct-level list, `#[ui(default(interaction.focusable = true, …))]`, was considered and rejected: a control that changes several defaults would carry a long attribute.

### Content on the field

The member that receives a type's content is marked where it's declared, with `#[ui(content)]`, and the struct-level `#[ui(content = name)]` is removed, so renaming it can't leave a stale name behind. Content comes in two kinds, and `TypeInfo.content` says which, taking the place of the [loader design](loader-values.md)'s separate `TypeInfo.add_child`:

```rust,ignore
pub enum ContentInfo {
    /// A property that takes the content as its value, such as `ContentState`'s
    /// `Property<Content>`, which accepts text, an element or data (#84). The loader sets it
    /// through the property's `PropertyAccess`, as for any property.
    Property(PropertyRef),
    /// A collection field that takes child elements: `Children` or `Child`, which link them into
    /// the tree (section 4), or a value collection such as `Vec<GradientStop>`, which takes each
    /// staged value out of the tree into the field.
    /// `add_child` is generated by the derive: it calls the field's `UiCollection::add_child`
    /// with an accessor to the field built in.
    Collection {
        field: &'static str,
        add_child: fn(&mut UiTree, NodeId, NodeId) -> Result<(), ValueError>,
    },
}
```

A property may be marked in a property group, as `ContentState.content` is: the group's derive exposes `const CONTENT: Option<&'static PropertyInfo>`, and the outer derive builds the `PropertyRef` with the group's field, the way `PropertyRef` already names group properties. A `Children` or `Child` field is declared on the type itself, as every panel's `children` is (section 5); a group holds properties and the methods that use them. A type has at most one content member, counting its groups: the derive checks its own fields, and a `const` assertion over its groups' `CONTENT` checks the rest. A single child is a `Child` field, not a `Property<Option<NodeId>>`, so the tree link has no second copy; content that may be text or data stays a property, since it isn't always a node.

### Group names

The property groups are renamed after their fields: `LayoutProperties` becomes `Layout`, `AppearanceProperties` `Appearance`, `InteractionProperties` `Interaction` and `IdentityProperties` `Identity`. Each group holds methods as well as properties (`Layout::measure`, `Interaction::hit_test`), so the suffix described only half of them, and `field: Type` now reads the same everywhere: `layout: Layout`, `panel: Panel`. The derive keeps its name, `UiProperties`, since properties are what it generates. The test-local `Panel` structs in `artic-platform/tests/common/mod.rs` and the `artic-core` tree docs are renamed so that `Panel` names one thing.

## 2. Enums in `artic-layout`

`#[derive(UiEnum)]` generates a `FromStr` whose error is `ParseEnumError`, which lives in `artic-core`. The derive names it through the first of its candidate crates the calling crate depends on. `UiEnum` gets a candidate list of its own, `artic`, `artic-registry`, then, new here, `artic-core`, whose `__private` module re-exports `ParseEnumError`; `UiType` keeps its list without `artic-core`, since its output needs the registry's descriptors. Until now the candidates stopped at `artic-registry`, which is why `artic-layout`, depending only on `artic-core`, parsed its two alignments by hand.

`artic-layout` depends on `artic-macros` and derives the parser for `HorizontalAlignment`, `VerticalAlignment` and `Orientation`; the hand-written parsers are deleted:

```rust,ignore
/// The axis a panel stacks or wraps its children along.
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Hash, UiEnum)]
pub enum Orientation {
    Horizontal,
    #[default]
    Vertical,
}
```

`Orientation` sits in `sizing.rs` beside the alignments, where a contributor looks for layout vocabulary, and `artic-layout` re-exports it from its root with them (`pub use sizing::{HorizontalAlignment, Orientation, …}`). The new edge makes no cycle: `artic-macros` depends only on `artic-ident`, which depends on nothing, and its output names crates the caller already depends on. A proc macro runs on the build machine, so the web target gains nothing.

## 3. Collapsed children

A `Collapsed` element takes no part in layout. Today it measures to zero, so a panel can't tell it from a visible element that is empty, and `StackPanel` would put spacing around it. `artic-layout` learns the idea without naming `Visibility`:

```rust,ignore
pub trait Layoutable {
    fn measure(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size;
    fn arrange(&self, cx: &mut ArrangeCx<'_>, rect: Rect);
    /// Whether the node takes no part in layout. By default, false.
    fn collapsed(&self) -> bool {
        false
    }
}
```

`#[element]` implements it from `appearance.visibility`. The manager leaves collapsed children out of `MeasureCx::children()` and `ArrangeCx::children()`, and so out of `measure_children` and `arrange_children`, so no panel writes code for them. A container that names a collapsed child directly gets the same answer: `MeasureCx::measure` returns zero without measuring it and `ArrangeCx::arrange` does nothing, so no path leaves it with a size or rectangle. Its subtree is covered by the rule `element.md` already gives the manager: children a measure didn't measure are forgotten with their subtrees, and the dirty and waiting passes don't measure forgotten nodes. The upward pass measures a dirty node only in the size it was last offered, and a forgotten node has none, so the change is passed to its parent instead, up to the nearest ancestor that is laid out, whose measure leaves the collapsed child out again. A descendant invalidated while its ancestor stays collapsed is therefore not measured. A collapsed node keeps no results: `desired` and `rect` return `None`, as for a child a measure skipped. A collapsed root lays out nothing: the measure pass that both `run` and `LayoutManager::measure` go through checks the root first and, when it's collapsed, drops the results of the root and its subtree and returns without measuring it, and `run` then arranges nothing.

Collapsing a child used to reach its parent as a desired size that changed to zero. Now the child isn't measured, so the manager watches membership instead: when a dirty node's `collapsed()` answer differs from the last pass, its parent's measure is marked dirty, the same path a removed child takes. `Layout::measure` and `Layout::arrange` lose their `Collapsed` branch, since the manager no longer calls them for a collapsed node; `Hidden` is measured and arranged as before.

The walks that follow layout skip a node it didn't lay out, with its subtree. Composition already skips a node and its subtree when `Nodes::layers` returns `visible: false` (the compositor's walk), so `ElementNodes::layers` returns that for a node with no layout rectangle, instead of drawing it at `Rect::ZERO`; hit testing follows the same rule, and #54's accesskit walk will too. `element.md`'s `Collapsed` row becomes: not laid out, no rectangle, skipped by drawing, hit testing and accessibility.

Layout arithmetic gets one rule for overflow, in place of fixes at each place a sum can grow: every addition, subtraction and scaling `artic-layout` does on positions and sizes saturates at the finite range when its operands are finite, returning `f32::MAX` or `f32::MIN` (that is, `-f32::MAX`) by sign instead of an infinity. An infinite operand is not overflow: an infinite available size, which `StackPanel` offers on its stacking axis, stays infinite through `available - margin` and the like, so a child still sees that it may take as much as it wants. That covers the `Rect`, `Size` and `Thickness` operations (`snap`, `deflate`, `inflate`, side totals, sums) and the position and alignment arithmetic in `measure_with` and `arrange_with`, which all go through one pair of private helpers, `add` and `scale`, so a new calculation can't miss the rule. Finite inputs then always give finite rectangles, which keeps the manager's rule, a finite desired size and rectangle, true however large the values a panel adds up, without each panel guarding every addition.

## 4. Children

The tree owns a panel's children; a panel keeps no list of its own. Two copies of "who are my children" would drift, and a method on the panel couldn't update both, since the panel lives inside the tree it would have to borrow. `Children` is an empty type that marks the content field, in `artic-element`:

```rust,ignore
/// Marks an element's children, as a UI language writes them: they become its logical and visual
/// children.
#[derive(Debug, Default, Clone, Copy)]
pub struct Children;

impl Children {
    pub fn add(tree: &mut UiTree, parent: NodeId, child: NodeId);
    pub fn insert(tree: &mut UiTree, parent: NodeId, index: usize, child: NodeId);
    /// Detaches `child` from `parent` in both trees; the node stays allocated.
    pub fn remove(tree: &mut UiTree, parent: NodeId, child: NodeId);
}
```

A single child works the same way, as a collection of at most one:

```rust,ignore
/// Marks an element's single child, as a UI language writes it: its only logical and visual child.
#[derive(Debug, Default, Clone, Copy)]
pub struct Child;

impl Child {
    pub fn get(tree: &UiTree, parent: NodeId) -> Option<NodeId>;
    /// Replaces the child. Checks first that the current child, if any, is `parent`'s child in
    /// both trees and that `child` can be linked in both, then links `child` and detaches the old
    /// child. Setting the current child again changes nothing. When a check fails, nothing changes.
    pub fn set(tree: &mut UiTree, parent: NodeId, child: Option<NodeId>);
}
```

`Children` and `Child` are for content whose logical and visual parent are the same element, as a panel's and a `Border`'s are. A templated control (#84) is different: its content is a logical child of the control and a visual child of a template part, which #84 links itself, one tree at a time. Linking a child under the same parent in both trees doesn't call `Element`, so `UiTree` does it; `Children` and `Child` are the fields a UI language fills through it.

The two trees can disagree, since a template gives a node different logical and visual parents, so a change to both is checked in both before either is made: otherwise the second link could fail after the first succeeded and leave the trees out of step. `UiTree::link_both(parent, index, child)` makes that check and then the link, returning `Result<(), LinkError>`: the parent's logical and visual children must be the same, in order (`ChildrenDiffer`), and both trees must accept the nodes and index. The link must also leave the combined logical and visual links free of cycles. `unlink_both(parent, child)` takes the parent and checks that `child` is its child in both trees (`NotAChild`), so it can't detach a node from another panel. `shared_children(parent)` returns the children both trees agree on, which `Child` reads to check it holds one at most.

`Children::add`, `insert` and `remove` panic when a check fails, as the `UiTree` methods do: in code, those are bugs. The loader reaches them through `UiCollection`, which returns the failed check as an error instead, since a UI language's source is input.

`UiCollection` changes so one trait serves both a collection that lives in the tree and one that lives in its field. The derive generates `add_child` for the content field, passing an accessor from the owner node to that field:

```rust,ignore
pub trait UiCollection: Sized {
    /// Adds `child` as content of `owner`. `field` reaches this collection inside the owner.
    fn push_child(
        tree: &mut UiTree,
        owner: NodeId,
        child: NodeId,
        field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
    ) -> Result<(), ValueError>;

    /// Checks the owner, then the child's type, and calls `push_child`.
    fn add_child(
        tree: &mut UiTree,
        owner: NodeId,
        child: NodeId,
        field: for<'a> fn(&'a mut UiTree, NodeId) -> Option<&'a mut Self>,
    ) -> Result<(), ValueError>;
}

// generated for StackPanel's content field:
//   |tree, owner, child| Children::add_child(tree, owner, child,
//     |tree, owner| tree.get_as_mut::<StackPanel>(owner).map(|panel| &mut panel.children))
```

Every implementation of a collection of elements calls `field` first, and refuses with `ValueError::WrongNode` an owner it doesn't reach, a node of another type, before changing anything. `Children` then links `child` into both trees, returning `ValueError::InvalidChild` (new), with the `LinkError`, when a check fails. `Child` does the same, and also refuses a child when the owner has one already, since a UI language gives a single-child element one child. A value collection such as `LinearGradientBrush`'s `Vec<GradientStop>` ([value objects](value-objects.md)) is served by one implementation in `artic-registry`, `impl<T: FromUiObject> UiCollection for Vec<T>` (#57), and `Arc<[T]>` by another: each refuses with `ValueError::NotStaged`, the tree untouched, a child that isn't a staged value (a stale id, the owner itself, or a node linked in either tree), then takes the staged value out of the tree with `T::from_object`, and only then calls `field` to push it, so a wrong owner is refused with `WrongNode` after the value is taken out and no staged value is left behind; no crate that defines a value type needs its own. A derived `ContentInfo` calls `UiCollection::add_child`, which checks the owner, then the child's type against `takes`, before `push_child`; the two value collections override it to call `push_child` at once, so a node type holding values, as a grid holds its row definitions, takes the staged value out on a wrong owner too. The `Vec<NodeId>` implementation is removed; nothing calls `push_child` yet. Its remaining uses move with it, in the same pull request: the collection check in `artic-registry`'s `__private`, the `children: Vec<NodeId>` fields in `artic-macros/tests/derive.rs`, and the expected output of the `ui_on_plain_field` trybuild case become `Children`.

The builder ([builder API](builder-api.md), #43) takes children in the same expression as the properties, before `build` has the tree. The ids wait in a wrapper, not in the node, since a relationship is tree data:

```rust,ignore
let ok = Button::new().content("Hi").build(tree);
let panel = StackPanel::new()
    .spacing(8.0)
    .children([ok])   // WithChildren<StackPanel, [Handle<Button>; 1]>
    .build(tree);     // builds the node, then links each child

/// A node waiting to be built, with the children to link once it is.
pub struct WithChildren<T, I> {
    node: T,
    children: I,
}

impl<T: UiType + Object, I: IntoIterator<Item: Into<NodeId>>> WithChildren<T, I> {
    pub fn build(self, tree: &mut UiTree) -> Handle<T>;
}
```

`build` checks that every item is in the tree and appears once before it allocates the node, and panics if not, since a repeated item would be linked twice and end up once: in code that is a bug, as for `Children::add`. Once those checks pass no link can fail, because a node that was just allocated has no ancestors to make a cycle and no children to collide with, so a failed build never leaves a parent or some of its children in the tree. Since every collection of child elements gets a builder method (#47), this is a contract on `UiCollection::push_child`: beyond the owner, the collection's `takes` list and the tree's link checks, it refuses a child only when its field is full, as `Child` refuses a second one. `build` checks the rest first, and panics on a refusal after allocating as a bug in the collection.

`WithChildren` is only for child elements, which are tree data. A value collection such as `Vec<GradientStop>` is node data, so its builder method writes the field directly, as a property's does: `LinearGradientBrush::new().gradient_stops([a, b])`, with the values built inline as the [value objects](value-objects.md) design builds them. The derive generates a method named after the content field: `.child(item)` for a `Child` field, which wraps `Some(item)` in the same `WithChildren`, and `.children(items)` (`.inlines(items)`, `.surfaces(items)`) for any other collection of child elements; a leaf gets neither. `WithChildren::build` adds each item through the type's content field, the path a UI language takes, so a second child for a `Child` field is refused the same way in both. `WithChildren` has no property methods, so `.children` comes last before `.build`, as children come after attributes in XAML. It is one generic type, unlike the per-type builder types `builder-api.md` rejects, and that document's "`build` links its children" becomes "`WithChildren::build` links them". #43 built `WithChildren` and the generated `.children` in this shape.

## 5. `Panel` and `StackPanel`

`Panel` is the property group every panel flattens, in `artic-controls`:

```rust,ignore
/// What every panel has: a background drawn under its children.
#[derive(Debug, UiProperties)]
pub struct Panel {
    #[ui(affects = render)]
    pub background: Property<Option<Brush>>,
}

impl Panel {
    /// Fills the element's bounds with `Background`, if it's set.
    pub fn render(&self, cx: &RenderCx<'_>, scene: &mut SceneBuilder);
}
```

Every panel's `Background` is the same property with one key, so a style that sets `Background` works on any panel. Each panel declares its own `#[ui(content)] children: Children`, so a type's content is visible where the type is. There is no `<Panel>` element.

`StackPanel` has `Orientation`, `Vertical` by default, and `Spacing`, 0 by default. Below, the stacking axis is height when `Vertical` and width when `Horizontal`, and the cross axis is the other.

| Step | Rule |
| --- | --- |
| Measure | each child is offered the panel's available cross size and infinity on the stacking axis. The desired stacking size is the children's sum plus `Spacing` between each pair; the desired cross size is the largest child's. No children gives 0×0 |
| Arrange | children are placed from the start of the stacking axis with `Spacing` between them. Each slot is as long as the child asked for on the stacking axis and as wide as the panel on the cross axis; the child's own margin and alignment place it inside. Space left over stays empty, and children past the end are still arranged |
| `Spacing` | a value that isn't a finite number of 0 or more counts as 0, so children don't overlap by accident |
| Overflow | sums and positions along the stacking axis use the saturating operations of section 3, so a huge `Spacing` or huge children can't add up to infinity |
| Render | `self.panel.render(cx, scene)` |
| Accessibility | nothing added: the default role is `GenericContainer` |

Measure and arrange are each written once, over a private `Axis` helper that splits a size into its stacking and cross parts and joins them back.

## 6. Grid

`Grid` lays its children out in cells. For example, at a width of 400, if the first child needs 100,
the three columns below get 100, 100 and 200 logical pixels.

```xml
<Grid xmlns="https://artic.rs/ui" ColumnDefinitions="Auto,*,2*" RowDefinitions="40,Auto">
  <Border Width="100" />
  <Border Grid.Column="1" Grid.ColumnSpan="2" />
  <Border Grid.Row="1" Grid.Column="2" />
</Grid>
```

Each axis without definitions gets a single star track. Lists use commas or whitespace.
`Auto` ignores case. A number sets a fixed size, `*` means one share and `2*` means two.
Keep the weight next to the star. Writing `2 *` creates two tracks, a fixed 2 and a star.
Numbers must be finite and nonnegative. Negative zero means zero. An empty item is an error.
A definition list in text holds at most 1,024 tracks per axis, and a longer list fails with
"more than 1024 items".

Only children of a grid may set `Grid.Row`, `Grid.Column`, `Grid.RowSpan` and `Grid.ColumnSpan`.
Indices start at 0 and default to 0. Spans default to 1 and must be positive. A start past the
last track lands on it, and a span stops there even if adding its length would overflow.
Cells may overlap. Drawing and accessibility keep the children's visual order, skipping collapsed
children. The grid draws its background first and has the default `GenericContainer` role.

### Measuring tracks

For each axis, a child spanning any Auto track gets an infinite constraint. Otherwise, it gets
the sum of its fixed lengths and resolved star shares. On an infinite axis, stars count as Auto
throughout measure. This gives the following order.

1. Start fixed tracks at their lengths. Measure children that need no star sizes. Also measure
   children in Auto columns and star rows at infinite height so they can size the columns.
2. Grow each Auto track to the largest request on that track alone. Spread column spans from
   shortest to longest, in document order for ties. Divide the excess above the sum of the
   spanned minimums equally among the Auto tracks. With minimums of 50 and 30, a span needing
   120 adds 20 to each. Fixed and finite star tracks never grow from a span.
3. Split the remaining width among star columns. Measure children that need star widths but
   no star heights, growing individual Auto rows. Then spread the row spans from steps 1 and 3
   together, shortest first and in document order for ties, using the same rule as for columns.
4. Split the remaining height among star rows. Measure their children. Only a child that needed
   infinite height in step 1 to size an Auto column is measured twice. Its second measure keeps
   infinite width and uses the resolved row height.

On a finite axis, desired length includes all fixed and Auto lengths plus the smallest star
allocation that fits the requests, capped at the space left. For a child in star tracks without
Auto, subtract any fixed lengths in its span, floor the result at zero and divide by the span's
fraction of all star weight. Take the largest result, starting at zero. Skip a zero fraction
or a nonfinite result. Divide weights by the largest before summing so large weights keep their
ratio. When all weights are zero, stars receive no extra space.

### Arranging cells and moving children

Arrange keeps the fixed lengths and measured Auto minimums. On an axis measured at infinity
each star keeps its content minimum too. Divide any extra space by weight. For example, two
equal stars with minimums of 100 and 10 get 145 and 55 when arranged at 200. If the minimums
exceed the final size, children may extend beyond the grid.

A definition change invalidates the grid. A cell change queues `Affects::PARENT_LAYOUT` on the
child. At the next layout pass the manager marks its current visual parent for layout, so a
child can move even if its desired size stays the same.

### Differences from WPF

- With two equal stars and a child needing 100 in the first, the grid asks for 200 given room,
  where WPF asks for 100. This keeps the child's 100 when arrange divides by weight alone.
- A span over Auto and star tracks measures as Auto, where WPF measures it as star. This lets
  the Auto tracks absorb unmet demand without increasing a star minimum on a finite axis.

## 7. DockPanel

`DockPanel` gives each child a strip along one edge of the space left by earlier children.
Order decides which child gets a corner. Here the status bar spans the whole width because it
comes before the sidebar. Move the sidebar above the status bar in the markup and the sidebar
reaches the bottom of the panel.

```xml
<DockPanel xmlns="https://artic.rs/ui">
  <TextBlock DockPanel.Dock="Top" Text="Toolbar" />
  <TextBlock DockPanel.Dock="Bottom" Text="Status bar" />
  <TextBlock DockPanel.Dock="Left" Text="Sidebar" />
  <TextBlock Text="Content" />
</DockPanel>
```

Only direct children of a `DockPanel` may set `DockPanel.Dock` in a view. The edge defaults
to `Left`. The other choices are `Top`, `Right` and `Bottom`. The names ignore ASCII case.
A nested panel can dock to its parent and give its own children different edges.

### Measuring strips

Measure walks the children in order, skipping collapsed children. Offer each child the
available width minus the widths of earlier left and right strips, and the available height
minus the heights of earlier top and bottom strips. Each offer stops at zero on a finite
axis. An infinite axis stays infinite.

For each child, add its requested width and height to the width and height already used.
A left or right strip uses the new width. Its height contributes to the panel's desired
height without reducing the height left for the next child. A top or bottom strip uses the
new height and contributes to the desired width in the same way. On each axis the panel
asks for the larger of the total used and the largest contribution from the other strips.
An empty panel asks for zero. Finite sums saturate at `f32::MAX`.

For example, a left strip asking for 40×100 followed by a top strip asking for 200×30
needs a panel of 240×100. The top strip needs 200 beside the 40 already used. Both strips
fit within the first child's height of 100.

### Arranging strips

Arrange starts with the whole panel. Each child gets its requested thickness up to the
space left, and spans the rest of that edge. The next child gets a smaller rectangle to
dock in. Once an axis runs out of room, its length stays at zero.

`LastChildFill` defaults to `true`. The last child that takes part in layout gets the whole
remaining rectangle regardless of its edge. With `LastChildFill="false"` it takes a strip
like any other child and any space left stays empty. Both modes measure the same way.

Changing `Dock` queues `Affects::PARENT_LAYOUT` on the child so the panel remeasures even
when the child still requests the same size. Changing `LastChildFill` also remeasures the
panel. Children with unchanged constraints can reuse their measurements.

### Differences from WPF

- [WPF](https://github.com/dotnet/wpf/blob/5adc1d24c67851370b165724574466a46c93b4f5/src/Microsoft.DotNet.Wpf/src/PresentationFramework/System/Windows/Controls/DockPanel.cs#L261-L315) reserves the fill position for the final child in the list.
  In artic, if that child is collapsed, the preceding child still in layout fills the space.
- WPF gives a strip its requested thickness even when less room remains. Like
  [Avalonia](https://github.com/AvaloniaUI/Avalonia/blob/3c811ab374f668bdd9621caf5e938443c605ef88/src/Avalonia.Controls/DockPanel.cs#L215-L274), artic caps the strip at the width or height left.

## 8. Canvas

`Canvas` places each child at its natural size. Only direct children of a canvas may set
`Canvas.Left`, `Canvas.Top`, `Canvas.Right` or `Canvas.Bottom` in a view.

```xml
<Canvas xmlns="https://artic.rs/ui" Width="300" Height="200">
  <TextBlock Canvas.Left="20" Canvas.Top="10" Text="Start" />
  <Border Canvas.Right="12" Canvas.Bottom="8" Width="40" Height="20" />
</Canvas>
```

The text starts at (20, 10). The border starts at (248, 172). To find its left edge,
subtract the right offset and the border width from the canvas width (300 − 12 − 40).
For its top edge, subtract the bottom offset and height from the canvas height (200 − 8 − 20).

Measure offers each child infinite width and height. The canvas itself asks for zero
space regardless of its children. In an `Auto` grid cell, set `Width` and `Height` on
the canvas to reserve space, as in the example.

All four offsets start unset. With neither edge set on an axis, the child starts at
zero on that axis. A finite `Left` takes priority over `Right`, even when `Left` is zero.
Likewise, `Top` takes priority over `Bottom`. Negative offsets are allowed. The canvas
does not clip children that extend past its edges.

A non-finite offset counts as unset. For example, with `Canvas.Left="NaN"` and
`Canvas.Right="12"`, the child's right edge sits 12 pixels from the right of the canvas.
Changing an offset queues `Affects::PARENT_ARRANGE` on the child. Its current visual
parent arranges again without remeasuring the children.

### Differences from WPF

[WPF](https://source.dot.net/PresentationFramework/System/Windows/Controls/Canvas.cs.html)
rejects infinite offsets. In artic, either infinity counts as unset, just like `NaN`.

## 9. WrapPanel

`WrapPanel` fills a row from left to right. When the next child would make a nonempty
row too wide, that child starts a new row below it. An exact fit stays on the row.
An oversized child gets its own row. With `Orientation="Vertical"`, children fill a
column from top to bottom and the next column starts to its right.

```xml
<WrapPanel xmlns="https://artic.rs/ui">
  <Border Width="100" Height="12"/>
  <Border Width="80" Height="20"/>
  <Border Width="90" Height="30"/>
  <Border Width="60" Height="10"/>
</WrapPanel>
```

Given 250 pixels of width, the first two borders fit in 180. The third would bring
the total to 270, so the last two share a second row of width 150. The panel asks
for 180 by 50, the widest row and the sum of the two row heights (20 and 30).

By default each child measures in the available space and its desired size sets
its slot. `ItemWidth` and `ItemHeight` each fix one dimension of both the offer
and the slot. A zero width gives every slot zero width. A negative or nonfinite
value leaves that dimension unset. Collapsed children take no slot.

Measure breaks lines at the available extent. With infinite width, a horizontal
panel has one row whose width is the sum of the slot widths. With infinite height,
a vertical panel has one column. Sums of finite lengths saturate at `f32::MAX`.

Arrange breaks the lines again at the final size. A stretched panel may now fit
more children on a line. Each slot spans the full thickness of its line, so the
first border above gets a slot 20 pixels high. A child's own size and alignment
determine how much of the slot it uses.

Snapping both edges can shorten a panel. For example, two children each 125.15
pixels wide ask for 250.3 pixels together. At scale 1, a panel that fits them can
round down to 250. Arrange allows up to one device pixel of overrun, including
exactly one, so the last child stays on the line. The limit is `1 / scale` in
logical pixels, even with snapping off. A nonpositive or nonfinite scale gives
no extra room.

### Differences from WPF

- [WPF checks the item size when it is set](https://github.com/dotnet/wpf/blob/36778ab62f9092bb2233bcf6973509985a57aac8/src/Microsoft.DotNet.Wpf/src/PresentationFramework/System/Windows/Controls/WrapPanel.cs#L65-L69)
  and rejects negative values and infinities. Here they count as unset during
  layout. WPF and artic both accept zero.
- [WPF compares the line length to the final extent with `DoubleUtil.GreaterThan`](https://github.com/dotnet/wpf/blob/36778ab62f9092bb2233bcf6973509985a57aac8/src/Microsoft.DotNet.Wpf/src/PresentationFramework/System/Windows/Controls/WrapPanel.cs#L291-L304).
  The one-device-pixel allowance in artic depends on the display scale.

## 10. UniformGrid

`UniformGrid` gives every child an equal cell. It fills each row from left to
right, then starts the next row at the left edge. Only children that take part
in layout count, so a collapsed child leaves no hole.

```xml
<UniformGrid xmlns="https://artic.rs/ui">
  <TextBlock Text="A"/>
  <TextBlock Text="B"/>
  <TextBlock Text="C"/>
  <TextBlock Text="D"/>
  <TextBlock Text="E"/>
</UniformGrid>
```

With five children and both counts unset, the first row holds A, B and C.
The next row holds D and E, leaving the last cell empty.

| Counts set | Layout for `n` children |
| --- | --- |
| Neither | Round the square root of `n` up for the column count, then derive the rows. |
| `Columns` | Divide `n` by the column count and round up for the rows. |
| `Rows` | Divide `n` by the row count and round up for the columns. |
| Both | Keep both counts, even if some cells are empty or some children have no cell. |

A derived count is at least one. An explicit count must be positive. Each Rust
property holds an `Option<NonZeroUsize>`. Use `None` to leave the count unset.

Measure divides the available width by the column count and the height by the
row count. Each child with a cell gets that offer. An infinite dimension stays
infinite in the offer. For the desired size, multiply the widest child's width
by the columns and the tallest child's height by the rows. Each product stops
at `f32::MAX`. An empty grid asks for zero.

Arrange divides the final size the same way. Each cell starts where the cell
before it in the row ends, and each row where the row above ends, so neighboring
cells keep a shared edge after snapping. In a grid 300 by 200 with three columns
and two rows, every cell is 100 by 100.

A child beyond the last cell stays in `Children`. The grid skips it in both
passes. The layout manager walks its subtree to forget old results as described
in [section 3](#3-collapsed-children). Without a rectangle it takes no part in
drawing, hit testing or accessibility. Increasing the counts gives those children
cells again.

### Differences from WPF

- [WPF derives a square when both counts are unset](https://github.com/dotnet/wpf/blob/36778ab62f9092bb2233bcf6973509985a57aac8/src/Microsoft.DotNet.Wpf/src/PresentationFramework/System/Windows/Controls/Primitives/UniformGrid.cs#L278-L299).
  Five children get three columns and three rows there. Here they need only two rows.
- [WPF advances to more rows below the grid](https://github.com/dotnet/wpf/blob/36778ab62f9092bb2233bcf6973509985a57aac8/src/Microsoft.DotNet.Wpf/src/PresentationFramework/System/Windows/Controls/Primitives/UniformGrid.cs#L199-L223)
  when children outnumber the cells. Here the grid stops at its last cell.
- [WPF uses zero to request a derived count and offers `FirstColumn`](https://github.com/dotnet/wpf/blob/36778ab62f9092bb2233bcf6973509985a57aac8/src/Microsoft.DotNet.Wpf/src/PresentationFramework/System/Windows/Controls/Primitives/UniformGrid.cs#L51-L137).
  In artic, omit the count to derive it. `Rows="0"` and `Columns="0"` are errors,
  and the first row always starts in the first column.

## 11. Accessibility

Elements return their own node; the tree of nodes is built by #54's walk, which takes children from the visual tree in order and skips nodes that layout didn't place. Child order is that walk's job for every element, so `StackPanel` only checks its role here, and #54's `stack_panel_children_in_visual_order` checks its children's order, with collapsed children left out.

## 12. Documents that change

| Document | Change |
| --- | --- |
| `docs/architecture.md` | the group types renamed in the `artic-element` rule (`Layout`, `Appearance`, `Interaction`, `Identity`); `artic-layout` depends on `artic-core` and `artic-macros`; `artic-macros`' generated code may also name `artic_core::__private`; the rule about `artic-macros`' own tests covers dev-dependencies on any crate that uses the macros, `artic-element` included; the adapter rule gains that an adapter's tests may dev-depend on `artic-controls` for control goldens, since goldens belong to each renderer (#38), while the adapter's library still depends only on `artic-render` and `artic-platform` |
| `docs/design/builder-api.md` | children wait in `WithChildren`, and `WithChildren::build` links them in both trees; a single-child slot is a `Child` field, not `Property<Option<NodeId>>`, with `.child(item)` |
| `docs/design/loader-values.md` | `TypeInfo.add_child` becomes `TypeInfo.content: Option<ContentInfo>`; `ValueError` gains `InvalidChild(LinkError)` |
| `docs/design/element.md` | the group names; `ElementImpl::defaults` replaced by `override_defaults`; the `Collapsed` row and the paragraph on forgetting skipped children |
| Spec crate table | panels live in `artic-controls`, not `artic-layout` |
| Spec §3 | the `Border` example and the content rule use `#[ui(content)]` on the field, with `child: Child`; `#[ui(override_defaults)]` and `OverrideDefaults` join the attribute list; `UiEnum` is usable from any crate that depends on `artic-core` |
| Spec §7 element composition | the group types are `Layout`, `Appearance`, `Interaction` and `Identity`; a control changes a group's default through `override_defaults`, not `ElementImpl::defaults`; `Collapsed` takes no part in layout and has no rectangle |
| Spec §7 Panels | `Panel` is a property group with `Background`; each panel has its own `Children` |

## 13. What waits

| Feature | How it fits | Tracked in |
| --- | --- | --- |
| Child order in the accesskit tree | the walk in section 11 | #54 |
| Filling `Children` from a UI language | the loader calls `UiCollection::add_child` | the XAML runtime and compiler |
| Virtualization | a different panel over the same `Children` | #131 |

## 14. Testing

| Crate | Tests |
| --- | --- |
| `artic-macros` | `content_child_on_a_field`, `content_children_on_a_field`, `content_property_in_a_group`, `two_content_fields`, `struct_level_content`, `override_defaults_runs_after_field_defaults`, `override_defaults_without_an_impl`, `element_adds_derive_ui_type` |
| `artic-layout` | `collapsed_children_are_left_out`, `collapsing_a_child_remeasures_the_parent`, `showing_a_child_again_measures_it`, `collapsed_root_lays_out_nothing`, `measuring_a_collapsed_child_directly_does_nothing`, `measure_of_a_collapsed_root_is_none`, `infinite_available_stays_infinite`, `dirty_descendant_of_a_collapsed_child_isnt_measured`, the property test `geometry_stays_finite` (snap, deflate, inflate and `arrange_with` with every alignment, over huge finite rectangles, margins and scales), `alignments_parse_with_the_derive`, `orientation_parses_ignoring_case` |
| `artic-render` | `nodes_not_laid_out_are_not_drawn` (with a child under the node, which isn't drawn either) |
| `artic-element` | `panel_children_update_tree_links` (add, insert and remove, in both trees), `push_child_refuses_nodes_not_in_the_tree`, `add_checks_both_trees_before_linking`, `child_set_replaces_in_both_trees`, `child_set_leaves_a_mislinked_child_alone`, `second_child_is_refused`, `build_refuses_a_repeated_child`, `remove_leaves_another_parents_child_alone`, `knob_overrides_group_defaults` |
| `artic-controls` | `stack_vertical_measure`, `stack_horizontal_measure`, `stack_spacing_skips_collapsed`, `stack_arrange_positions_children` (both orientations), `stack_spacing_ignores_invalid_values`, `empty_stack_is_zero`, `stack_children_are_its_content`, `stack_panel_accesskit_node` (the role; child order is checked by #54's `stack_panel_children_in_visual_order`), and the property test `stack_invariants_hold` over random children in both orientations |
| `artic-controls` | `tests/dock_panel.rs` covers the four edges, child order, fill, collapsed children, finite and infinite constraints, changes to either property, the background and the accesskit node. `dock_invariants_hold` checks containment over random strips and scales. |
| `artic` | `dock_panel_children_in_visual_order` checks screen reader order when the first child docks below the second. |
| `artic-xaml-conformance` | `dock_panel.xaml` builds the same tree from both forms of `DockPanel.Dock`. Both back ends reject `outside_dock_panel.xaml` at the same attribute. |
| `artic-core` | `take_dirty_hands_over_parent_arrange_once` checks that the parent arrange queue leaves both layout queues intact. |
| `artic-layout` | `parent_arrange_arranges_the_parent_without_measuring` and `parent_arrange_survives_a_measure_only_pass` check when the parent arranges. |
| `artic-controls` | `tests/canvas.rs` covers edge offsets, priority, natural size, collapsed children, offset changes, the background and the accesskit node. `canvas_invariants_hold` compares cached and fresh layout across sizes, offsets and scales. |
| `artic` | `canvas_children_in_children_order` checks reading order when the second child sits above and to the left of the first. |
| `artic-xaml-conformance` | `canvas.xaml` checks both spellings of an offset, a nested canvas, and non-finite offsets. Both back ends reject `outside_canvas.xaml` at the same attribute. |
| `artic-controls` | `tests/wrap_panel.rs` checks both orientations, item sizes, exact fits, stretching, infinite limits, snapping and a property changed after the first layout. `wrap_invariants_hold` checks that a fresh manager finds the same lines. |
| `artic-controls` | `tests/uniform_grid.rs` checks explicit and derived counts, skipped cells, capacity changes, large counts, shared cell edges after snapping and a property changed after the first layout. `uniform_grid_invariants_hold` also checks containment. |
| `artic` | `wrap_panel_children_in_children_order` and `uniform_grid_children_in_children_order` check reading order across a column or row break. |
| `artic-xaml-conformance` | `wrap_panel.xaml` and `uniform_grid.xaml` compare the loaded and compiled trees. Both paths refuse `zero_columns.xaml` at the same value. |
| `artic-vello` | `dock_panel_docks_four_borders` shows four edge strips, a fill child and the panel background. |
| `artic-vello` | the golden `stack_panel_background`: a panel with a background and three fixed-size children |

The `artic-controls` tests use `artic_test::layout::Headless` to lay out real panels with
`Fixed` leaves. The dock panel, canvas, wrap panel and uniform grid tests use
`Fixed::offered` to check each child's last offer. The goldens build their trees in
`artic-vello/tests/goldens.rs`, following #38's rule that goldens belong to each renderer.
For these tests,
`artic-controls` depends on `artic-test` and `artic-vello` depends on `artic-controls`
(section 12).

## 15. Pull requests

| PR | Contents | Done when |
| --- | --- | --- |
| A | this document | approved |
| B | section 1: `#[element]` adding `derive(UiType)`, `override_defaults`, `#[ui(content)]` on fields, the group renames, with no change in behavior | the macro tests pass and every existing test passes after the renames |
| C | sections 2 and 3: `UiEnum` from `artic-core`, `Orientation`, the derived alignment parsers, `collapsed()`, the manager's filter, composition and hit testing skipping nodes not laid out, the saturating geometry, and the `architecture.md` and `element.md` changes | the layout and render tests pass |
| D | sections 4 and 5: `Children`, `UiCollection` on the tree, `Panel`, `StackPanel`, the controls tests and the golden; closes #44 | the tests in section 14 pass |

B and C are independent; D needs both.
