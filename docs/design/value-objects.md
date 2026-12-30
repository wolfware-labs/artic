# Design: value objects written as XAML elements

Issue: #32. Builds on: [loader values](loader-values.md) (#20). Related: #21 (builder API), #35 (`Color` and `Brush`), #43 (builder generation), #57 (loader values implementation).

Some XAML elements aren't UI nodes. `<SolidColorBrush Color="#3B82F6"/>` is a value, like a number: it ends up inside a property such as `Border.Background`, or in a resource dictionary, and never in the tree. The registry from #17 can only build nodes (`TypeInfo::new: fn(&mut UiTree) -> NodeId`). This document decides how both XAML paths build values, without `Box<dyn Any>` (D9) and without a second registry.

## Inventory

A type is a **node** if it lives in the tree: it has a parent, takes part in layout, input or rendering, or needs a `Handle<T>`. It is a **value** if it is only data that a property holds, copied into each place that uses it.

| Type | Spec | Kind | Why |
| --- | --- | --- | --- |
| `SolidColorBrush`, `LinearGradientBrush`, `GradientStop` | §7, #35 | Value | Paint data held by `Background`, `Foreground` and similar properties |
| `RowDefinition`, `ColumnDefinition` | §7 | Value | Sizing data in a `Grid`'s lists; not drawn or hit-tested |
| `KeyBinding` | §9 | Value | Gesture-to-command data in an element's input bindings |
| `Setter` | §8 | Value | A property and a value inside a `Style`; it is applied, never placed |
| `Style` | §8 | Value | A selector and setters held by resources and style lists |
| `DoubleTransition` and other transitions | §8 | Value | Animation parameters held by `Transitions` |
| Converters declared as resources | §6 | Value | Stateless helpers referenced by bindings |
| `Run`, `Bold`, `Italic` | §7 | Node | Inline text has a parent `TextBlock`, takes part in text layout and selection, and can carry `x:Name` |
| `ControlTemplate`, `DataTemplate` | §8 | Neither | The [template pass](templates.md) instantiates a `ControlTemplate` per control. Reading [deferred markup](loader-values.md#resources-and-templates-deferred-markup) for control templates follows in #84. A `DataTemplate` keeps deferred content for each use. |

Values are immutable Rust data (`Clone`, usually `PartialEq`). Unlike WPF's `Freezable` objects, they are never shared or mutated in place, so they need no freezing rules.

## Node and value types in the registry

`TypeInfo` gains a kind. Both kinds keep the one constructor signature:

```rust,ignore
pub enum TypeKind {
    /// The object stays in the tree.
    Node,
    /// The object is staged in the tree while its members are set, then moved into a property.
    Value,
}

pub struct TypeInfo {
    // existing fields …
    // `None` for a code type (#52), `Some` for every value type
    pub new: Option<fn(&mut UiTree) -> NodeId>,
    pub kind: TypeKind,                      // new
}
```

A single `fn` pointer type can't return a `Brush` for one entry and a `RowDefinition` for another, so a value constructor that returns the value is impossible without erasing its type. Instead, `new` **stages** a value: it allocates the value struct in the tree with its defaults, the loader sets its members through the usual thunks, and the target property then moves it out (below). The tree serves as a typed construction site; only what happens after construction depends on the kind.

A value type uses the same derive with a `value` flag. Its fields hold plain values.

```rust,ignore
#[derive(Debug, Clone, PartialEq, UiType)]
#[ui(value)]
pub struct SolidColorBrush {
    #[ui] pub color: Color,
    #[ui] pub opacity: f32,   // 1.0 in the type's own `Default`
}
```

| `#[ui(value)]` changes | Why |
| --- | --- |
| `#[ui]` fields are plain `T`; their `PropertyAccess` thunks assign the field and ignore `Precedence` | A value is immutable data, with no signals and no precedence stack; reactivity lives in the property that holds it |
| `TypeInfo.kind` is `TypeKind::Value` | Both back ends can tell nodes from values |
| `Event<A>` fields are a compile error | Values aren't in the tree, so they raise no events |
| A `NodeId` field, optional or not, is a compile error | A value taken out of the tree would leave the node there with no owner, and each copy would point at it. The derive refuses a field written `NodeId`; an alias fails the field's check, since a plain field's routes (`PlainRoute`) are text and objects, not a child |
| A content collection of values is allowed | `LinearGradientBrush` holds its `GradientStop`s in order. A node can also hold a `Vec<T>` or `Arc<[T]>` of values as its content. A collection can limit the items written in markup with `#[ui(content(max = N))]`. The loader passes those items to `add_children` in one batch. |
| The type must be `Clone` and implement `Default` itself | Each use gets its own copy; `new` stages the default |
| It implements `UiValue` and gets no builder methods | `UiValue` is how a value takes itself (below); the type keeps its own constructors, such as `SolidColorBrush::new(color)` |

A type accepts text and elements through `#[ui(value, text)]` with `FromStr` and `ToRust`.
Grid's definition lists use this form. A text assignment parses the list, while individual
definition elements build the same value.
A value declared with `#[ui(value)]` accepts its object form.

## From a staged object to the property's type

A property can hold a family of values. For example, `Border.Background` holds an optional
`Brush`, and each brush element names a concrete struct. The target type declares which
objects it accepts and how to take them from the tree.

```rust,ignore
pub trait FromUiObject: Sized {
    const CONVERT: bool = true;
    fn objects() -> &'static [&'static TypeInfo];
    fn from_object(tree: &mut UiTree, object: NodeId) -> Result<Self, ValueError>;
}
```

The blanket implementation for `T: UiValue` lists only `T::TYPE_INFO` and sets `CONVERT` to
`false`. A family such as `Brush` lists its members and keeps `CONVERT` true even if it accepts
only one type. It implements `From` for each member so code can use the same conversions.

The blanket impl and a family's impl don't conflict: only the crate that owns `Brush` could make it a `UiValue`, so Rust's coherence rules accept both. Both check the object's type with `downcast` on `dyn Object` in `artic-core`, which gives back an object of another type unchanged, so `Brush` tries its kinds in turn and no `Box<dyn Any>` leaves the tree. A `UiValue` is an `Object` for that reason: its object is staged as a node.

Only values take themselves. Taking an object out of the tree (`UiTree::take`) disposes its properties, as freeing it does, so a node type's object would come out with dead `Property` fields; a value's fields are plain data, and lose nothing. A property whose value type is a node type refuses an object with `WrongType`, as it refuses text.

The [loader values](loader-values.md) thunk `set_object` for `Property<V>` or `Property<Option<V>>` is then `V::from_object(tree, object)?` followed by `set_at(level, value)`. The derive can't know at macro time whether `V` implements `FromUiObject`, so `set_object` is generated for every property and converts through the route the value type's `Written::FromObject` names: `TakesObject` calls `from_object`, and `RefusesObject` takes the object out of the tree and returns `ValueError::WrongType { expected, found: "an object" }`. `#[derive(UiType)]` writes `TakesObject` for a `#[ui(value)]` type and `RefusesObject` otherwise; `Brush` implements it by hand with `TakesObject`. A type that implements `UiType` by hand implements `Written` too: for a node type, `artic_core::node_type_value!(T)` writes `AsObject` with `RefusesObject`; a hand-written value type, taken through `FromUiObject`, writes `AsObject` with `TakesObject` out. Each property a derive declares with an object type checks at compile time that the type's `TypeInfo::kind` fits its route (`Value` with `TakesObject`, `Node` with `RefusesObject`), so a value type written with `node_type_value!` fails to compile at that property instead of refusing every staged value at run time. `PropertyAccess.set_object` is therefore always present, not an `Option` (the loader values design is updated accordingly).

## Checking a property element

`PropertyInfo::objects` is a function that returns the types a property accepts. The derive
uses `ObjectRoute::objects` and `ObjectRoute::CONVERT` for plain fields and properties,
including the inner type of an `Option`. Hand-written descriptors use `with_objects` to list
accepted types. The list is available even without runtime setters or literal writers.

For one or more elements in an ordinary property member, the checker applies these rules in
order.

1. An empty list of accepted types rules out every element. The error points at the first one.
2. A single element of an accepted value type supplies the property directly.
3. If the property accepts exactly one type, and that type is a constructible value with a
   collection as its content and no builder method, the checker can supply the collection
   implicitly. Every item must be a value that the collection's `takes` accepts. The checker
   inserts the collection around the items in their written order. For example,
   `<Grid.RowDefinitions>` holds individual `RowDefinition` elements. Each axis accepts up to
   `Grid::MAX_TRACKS` (1,024) definitions.
4. Otherwise the first unacceptable element gets an error. A second direct object where the
   property takes only one value also points back to the first. When a list mixes items and
   direct values, the checker first reports any element that is neither an item nor an accepted
   value. Otherwise it reports the first direct value as an item of the collection.

A collection of values (`method: None`) follows the same item rule whether a node or a value
owns it. Each item is a value, never a child node. The limit counts only the items written
in markup. The checker reports the first accepted item past the limit at that item's location.
Write `GradientStop` elements inside `LinearGradientBrush`. Writing a separate
`LinearGradientBrush.Stops` property element gives an error at that member.
The checker also rejects nonblank text in a value collection, elements
on an attached property and attached properties on a value. A value cannot serve as a view's
root or as a child node.

The reader and checker reject all six XAML directives on a value at the attribute.

| Directive | Reason |
| --- | --- |
| `x:Name` | Only a node can provide a handle. |
| `x:Key` | Resource keys require dictionary support (#111). |
| `x:Class` | A value has no code type. |
| `x:FieldModifier` | A value has no named field in the view. |
| `x:Uid`, `x:DataType` | These apply to elements of the tree. |

## Loader steps

For `<Border.Background><SolidColorBrush Color="#3B82F6"/></Border.Background>`:

1. Resolve `SolidColorBrush` in the registry. Its `kind` is `Value`.
2. Stage it: `info.new`, which every value type has, allocates a `SolidColorBrush` with its defaults.
3. Set its members through their thunks: `Color`'s `set_text("#3B82F6")` parses a `Color` and assigns the field.
4. Call `Background`'s `set_object(tree, border, staged, Precedence::Local)`.
5. The thunk calls `Brush::from_object`, which takes the `SolidColorBrush` out of the tree with `UiTree::take` and converts it with `Brush::from`, then calls `background.set_at(Local, Some(brush))`.

`set_object` always takes the staging node out of the tree, on success and on error, so no value is left there. It refuses, with `ValueError::NotStaged` and the tree untouched, an object that isn't a staged value: a stale id, the owner itself, or a node linked in either tree. A staged value is a detached leaf, so taking it out frees nothing else.

For either kind of owner, the loader stages the items written in markup and calls
`ContentInfo::Collection`'s `add_children` once for the whole batch. A successful batch replaces
the field's items in written order. A refused batch leaves the field's items as they were.
When markup supplies no items, the loader skips the call and keeps the defaults. Calling
the descriptor directly with an empty batch clears the field.

The generated operation checks the limit first. A batch over the limit leaves every value
staged. Otherwise the operation sets the old items aside and calls `UiCollection::add_children`
on the empty field. If the collection refuses the batch, the operation restores the old items.
The collection determines which staged values it consumes. A `Vec<T>` calls `add_child` in
order until the first error. An `Arc<[T]>` checks that every id is distinct and staged before
taking any values. It takes the items into a vector and builds one shared slice without copying
the old items. On failure the loader frees the remaining staged nodes.

Adding one item through the descriptor's `add_child` still appends it and counts existing
items toward the limit.

When a reload keeps the root, `build_into` builds the fresh view first. A failure leaves the
kept node unchanged. After success, each object property on the kept root gets a newly staged
value because the first write consumed the previous one.

## Compiled output

The compiler starts with the type's default value and assigns only the fields written in
markup. Those fields must be visible to the generated code in the app crate. If markup
writes a field that the app crate can't access, Rust reports a privacy error when the
view is built. Unwritten fields may stay private, and the type may be `#[non_exhaustive]`.

The builder accepts `impl Into<Brush>`, so the block returns a `SolidColorBrush`. An outer
`.into()` would leave its target ambiguous (E0283).

```rust,ignore
::artic::controls::Border::new()
    .background({
        let mut __value: ::artic::render::SolidColorBrush = ::core::default::Default::default();
        __value.color = ::artic::render::Color::rgb(0x3B, 0x82, 0xF6);
        __value
    })
    .build(tree)
```

When markup supplies no fields or items, the compiler writes
`<T as ::core::default::Default>::default()` for the concrete type `T`. When it assigns
fields, the compiler allows `clippy::field_reassign_with_default` on the outer block of
the builder argument. Rewriting the block as an initializer could require access to
private fields.

A plain field has a concrete type. The compiler wraps a supplied optional field in `Some`
and writes `None` for an explicit null. It converts a nested family member with `.into()`
when `PropertyInfo::convert_object` is true. A hand-written descriptor can request that
conversion with `with_object_conversion()`.

After setting a value's fields, the compiler assigns
`__value.items = [first, second].into();` to build a `Vec<T>` or `Arc<[T]>` in document
order. As in a loaded view, the written items replace the default collection's items.
The descriptor's `convert_items` comes from `UiCollection::CONVERT_ITEMS`. If true, each
member converts before the array does. A gradient uses its `GradientStop` values directly.

For a node, the derive names the builder method after the content field. Like a property's
builder method, this setter has the field's visibility. The compiler passes the items as
one array. For example, a `Rack` with a `stops: Vec<Stop>` field takes two stops through
`.stops`. The method converts the array to the field's type and returns the node. The same
call works for `stops: Arc<[Stop]>`.

```rust,ignore
Rack::new()
    .stops(
        #[allow(
            clippy::field_reassign_with_default,
            reason = "markup sets only the fields it writes"
        )]
        { [first, second] }
    )
    .build(tree)
```

## Resources

The following resource examples describe the planned dictionary and lookup behavior (#111
and #112). They use a brush keyed by `Accent` and a reference
`Background="{StaticResource Accent}"`.

| Path | Storage | At each use |
| --- | --- | --- |
| Loader | The resource's infoset node, unconverted ([deferred markup](loader-values.md#resources-and-templates-deferred-markup)) | Run the loader steps above on the stored node |
| Compiled | No runtime dictionary for static resources: one generated function per resource | `border.background.set(Some(resource_accent().into()))` |

```rust,ignore
// compiled output for the resource itself
fn resource_accent() -> SolidColorBrush {
    SolidColorBrush::new(COLOR_3B82F6)
}
```

Both paths produce one value per use, and a missing key stays a compile error in the compiled path (§8). `{DynamicResource}` needs a runtime dictionary built on signals; that is #113.

A node written as a resource (`<Button x:Key="…"/>`) is built anew at each use, because deferred markup instantiates per use. WPF would share one instance and fail when it gets a second parent; artic doesn't.

## `x:Name` on values

Both paths report ``x:Name names an element; `SolidColorBrush` is a value`` at the attribute.
A `Handle<T>` (§9) points at a node. The brush lives in the property after the write, so
there is no node to name.

## Walkthrough: the §4 brush resource

```xml
<UserControl.Resources>
  <SolidColorBrush x:Key="Accent" Color="#3B82F6"/>
</UserControl.Resources>
…
<Border Background="{StaticResource Accent}"/>
```

**Compiled path.** The compiler emits `resource_accent()` as above and, for the `Border`, `border.background.set(Some(resource_accent().into()))`. Type mismatches are found while compiling the generated code.

**Loader path.**

1. Loading `UserControl.Resources` stores `Accent`'s infoset node and span in the control's dictionary.
2. Loading the `Border` meets `{StaticResource Accent}` on `Background` and resolves the key by walking up the logical tree.
3. It runs the loader steps on the stored node: stage a `SolidColorBrush`, set `Color`, then call `Background`'s `set_object`.
4. `Brush::from_object` converts the staged brush, and `background.set_at(Local, Some(brush))` stores it.
5. Had `Accent` been a `GradientStop`, step 4 would return `WrongType { expected: "Brush", found: "an object of another type" }`, reported at the `{StaticResource Accent}` span with a note at the `x:Key`, which names the resource's type.

## Changes to other issues

| Issue | Change |
| --- | --- |
| #35 `Color` and `Brush` | `Brush` implements `From` for each brush struct and `FromUiObject` written in terms of them |
| #57 Loader values | `#[ui(value)]` in the derive: plain fields, `TypeKind::Value`, no events, no `NodeId` fields, `Clone` and `Default` required, `UiValue`, no builder methods. Stage values with `TypeInfo::new`; `set_object` always present and calling `FromUiObject`; take the staging node out in every case. `artic-render` depends on `artic-registry` and `artic-macros` so its brushes derive it |
