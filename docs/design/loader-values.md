# Design: typed values in the runtime loader

Issue: #20. Implemented by: #57. Related designs: #32 (value objects), #31 (attached properties and value providers), #21 (builder API).

The runtime loader (spec §5, hot reload and `xaml-runtime`) reads XAML text and builds the same tree the compiled path builds. The compiled path knows every type while it generates code. The loader knows only strings and registry entries, yet it must end up calling a typed `Property<T>::set_at`. This document decides where the type `T` is known, without `Box<dyn Any>` and without `TypeId`-keyed downcasts in any public API (D9).

## Constraints

- **D9:** the spec's original `Value::Parsed(TypeId, Box<dyn Any>)` is rejected. No value travels through the loader with its type erased.
- **D1:** no string-path reflection for bindings. This design doesn't touch bindings; `{Binding}` follows the markup extension contract below and is designed in #96.
- **§3 rule 2:** `Written::from_text` uses the value type's `FromStr` by default. For `bool` it accepts `true` and `false` in any ASCII letter case. There is no separate converter API.
- **Inputs:** the loader walks the infoset from spec §4 (`XamlNode`, `Member`, `MemberKey`, `Span`). #23 implements those names; this design is written against the spec.
- **Outputs:** writes go to #13's `Property<T>::set_at(Precedence, T)` and `clear`. No new level type.

## Value sources

| Source | Example | What the loader ends up holding |
| --- | --- | --- |
| Attribute text | `Padding="4,8"` | Text |
| Property element with text | `<Border.Padding>4,8</Border.Padding>` | Text |
| XAML primitive | `<Border.Width><x:Double>8</x:Double></Border.Width>` | Text (`"8"`) |
| Property element object | `<Border.Background><SolidColorBrush Color="#3B82F6"/></Border.Background>` | An object of a UI type |
| Child element | `<Border><TextBlock/></Border>` | A child node |
| Collection items | `<StackPanel><A/><B/></StackPanel>` | Child nodes, in order |
| `x:Null` | `Background="{x:Null}"` | Null |
| `{StaticResource}` | `Background="{StaticResource Accent}"` | The resource's deferred markup, then one of the above |
| Style `Setter` | `<Setter Property="Padding" Value="4"/>` | Text or an object, at precedence `StyleSetter` |
| `{x:Static}` | `Width="{x:Static my_controls::sizes::WIDE}"` | The registered item's `StaticInfo` and the use's span |
| Other markup extensions | `{Binding …}` | One of the five inputs (see the contract below) |
| Attached property | `Grid.Row="1"` on a `Button` | Text, usually |
| Template content | `<ControlTemplate>…</ControlTemplate>` | The template pass builds an instance per control. Reading the markup follows in #84. |

The five inputs are **text**, **a child node**, **an object**, **a static item** and **null**.

## Options

| | Option A: erased values | Option B: typed thunks (chosen) |
| --- | --- | --- |
| Where `T` is known | In the value: `Box<dyn Any>` tagged with a `TypeId`, downcast by the setter | In generated functions: each property gets small functions whose signature is type-free and whose body is typed |
| How text becomes `T` | The loader would need a per-type parse function returning an erased value | The thunk calls `Written::from_text` and then `set_at` directly |
| How a `{StaticResource}` reaches `Property<T>` | Store erased values in the dictionary, downcast at use | Store the resource's markup, convert it at use through the target property's thunks |
| Type mismatch | Found by a failed downcast, far from the markup | Found inside the target's thunk, reported at the use site's span |
| Fits D9 | No | Yes |

Also rejected:

- **A closed enum of value kinds** (`Value::Brush`, `Value::Thickness`, …). It can't represent an app's own types, which §3 rule 5 requires ("adding a type from any crate needs only the derive").
- **A type-level loader token** to stop compiled code from calling the thunks. Rust can't restrict construction to one other crate, and `artic-registry` sits below the loader, so the token would have to be public. The test below proves the property instead.
- **Building each resource once and cloning it per use.** It needs an extra clone thunk and `T: Clone` for every resource type, and gains nothing observable over deferred markup for immutable values.

## Chosen design

### Thunks on the existing descriptors

`#[derive(UiType)]` (#18) and `#[derive(UiProperties)]` already analyze every property field and know its type. They also emit one `PropertyAccess` per property. The loader calls these function pointers; it never names a property's type.

```rust,ignore
// artic-registry

pub struct PropertyInfo {
    pub name: &'static str,
    pub field: &'static str,
    pub value_type: &'static str,
    pub value_type_id: Option<fn() -> std::any::TypeId>,
    /// Whether the property takes null: its type is an `Option`.
    pub nullable: bool,
    pub affects: Affects,
    pub inherits: bool,
    // new; `Some` with the registry's `access` feature
    pub access: Option<&'static PropertyAccess>,
}

/// How the loader writes one property. Signatures are type-free; bodies are typed.
pub struct PropertyAccess {
    /// Parses `text` with `Written::from_text` and sets the value at `level`.
    pub set_text: fn(&mut UiTree, NodeId, &str, Precedence) -> Result<(), ValueError>,
    /// Sets a node, for properties that hold one (`Property<NodeId>` / `Property<Option<NodeId>>`,
    /// such as `DataContext`). Present for every property; other value types return
    /// `ValueError::WrongType`.
    pub set_node: fn(&mut UiTree, NodeId, NodeId, Precedence) -> Result<(), ValueError>,
    /// Converts a built object into the value type with `FromUiObject` and sets it. Present for
    /// every property; types that can't come from an object return `ValueError::WrongType`.
    pub set_object: fn(&mut UiTree, NodeId, NodeId, Precedence) -> Result<(), ValueError>,
    /// Sets `None`, for `Property<Option<T>>`. Present for every property; the others return
    /// `ValueError::NotNullable`.
    pub set_null: fn(&mut UiTree, NodeId, Precedence) -> Result<(), ValueError>,
    /// Gets an item of the property's exact value type and sets its clone at `level`.
    pub set_static:
        fn(&mut UiTree, NodeId, &'static StaticInfo, Precedence) -> Result<(), ValueError>,
    /// Empties `level`, when a style stops matching or a reload removes the attribute.
    pub clear: fn(&mut UiTree, NodeId, Precedence) -> Result<(), ValueError>,
}

pub struct AttachedPropertyInfo {
    // existing fields …
    pub value_type_id: Option<fn() -> std::any::TypeId>,
    // new, whether the attached property takes null
    pub nullable: bool,
    // new; `Some` with the registry's `access` feature; writes the node's attached value of the
    // owner's key
    pub access: Option<&'static PropertyAccess>,
}

pub struct TypeInfo {
    // existing fields …
    /// A property or collection. A collection adds a child node with `add_child`
    /// or accepts a batch of staged values through `add_children`.
    // replaces `content: Option<&str>` and a separate `add_child`
    pub content: Option<ContentInfo>,
}

/// Why a thunk refused a value. Positions are added by the loader.
pub enum ValueError {
    /// The text didn't parse. `Written::from_text` supplies `message`.
    Parse { expected: &'static str, message: String },
    /// `x:Null` on a property whose type isn't `Option<T>`.
    NotNullable { property: &'static str },
    /// An object or resource of the wrong type.
    WrongType { expected: &'static str, found: &'static str },
    /// The target node isn't the property's owner type.
    WrongNode,
    /// The child can't be linked to its parent.
    InvalidChild(LinkError),
    /// An object given as a staged value that isn't one: a stale id, the owner itself, or a node
    /// linked in either tree.
    NotStaged(NodeId),
    /// The collection would exceed its limit. The caller frees the staged values.
    TooManyItems { max: usize },
    /// A second child for an element that takes one.
    OneChildOnly,
    /// A child of a kind the content doesn't take.
    UnexpectedChild { expected: String },
}
```

Function pointers are `Copy`, `const`-friendly and fit in the `static` descriptors from #17.

What the derive generates for `Border.padding`, shown as plain Rust:

```rust,ignore
fn padding_set_text(
    tree: &mut UiTree,
    node: NodeId,
    text: &str,
    level: Precedence,
) -> Result<(), ValueError> {
    let value = Thickness::from_text(text).map_err(|message| ValueError::Parse {
        expected: "Thickness",
        message,
    })?;
    if !tree.contains(node) {
        return Err(ValueError::WrongNode);
    }
    let padding = tree.property(node, Border::PADDING).ok_or(ValueError::WrongNode)?;
    padding.set_at(level, value);
    Ok(())
}
```

The thunk finds its property by key with `UiTree::property`, not through the owner's type. A property group's property, such as `Margin` in the `layout` group every control holds, has one `PropertyInfo` and one key for all of them, so its one access writes it on any node that holds the group; a node without the key, or no longer in the tree, is `WrongNode`. Finding a property by key visits every property the node holds. Only the loader pays that: compiled views call typed setters with values written at build time. `cargo bench -p artic-controls --bench loader` compares an access with parsing the same text and setting the field directly.

Every entry is a plain function, present for every property, and refuses what its property can't take, so the loader calls one and reports what it returns. `set_node` is present like `set_object`: the derive can't tell at macro time that a value type is `NodeId`, so the conversion is the one the value type's `Written` impl names, as for text: `NodeId` is written as a child (`AsChild`), and a property of any other type refuses a node with `WrongType`.

`set_object`'s body converts the built object with the value type's `FromUiObject`, which checks "is this a `T`?" with `T` known statically, the same check `UiTree::get_as::<T>` already makes. It happens inside typed code; the loader and the public API never see `Any`. How value objects such as `SolidColorBrush` are staged and converted is the [value objects design](value-objects.md).

### Registered items

`#[ui_static]` registers a `StaticInfo` with the item's path and a function that returns its
`TypeId`. With the registry's `access` feature, the macro calls `StaticInfo::with_getter` with
a reference to a function pointer of type `fn() -> V`. The descriptor stores the reference
privately as `&'static (dyn Any + Send + Sync)`. Only the function pointer loses its type in
storage. The getter returns a typed clone.

The checker compares the item's type identity with the property's `value_type_id`. A missing
identity or a mismatch stops the assignment. For a property of type `V` or `Option<V>`, the
generated `set_static` thunk calls `item.getter::<V>()` to recover the typed function pointer.
A missing getter or one with a different return type gives `ValueError::WrongType` before any
write. Otherwise the getter clones the item, and the thunk sets the value at the requested
precedence, wrapping it in `Some` for an optional property. A refusal points at the extension.

Compiled views emit a direct `Clone::clone` call at the item's Rust path. They need neither the getter nor a registry lookup when the app runs.

### Precedence

`Precedence` is a plain parameter. The loader passes `Local` for attributes and child elements, `StyleSetter` for style setters, and calls `clear(StyleSetter)` when a selector stops matching (spec §8). `Inherited` is never passed: the tree sets it (#15).

### Spanned errors

Thunks know types but not positions. The loader knows the span of the attribute, element or `{StaticResource …}` it is processing, and wraps every `ValueError` into a #29 `Diagnostic` at that span. For resources, the diagnostic adds a "defined here" note at the resource's `x:Key`.

### Resources and templates: deferred markup

A resource dictionary maps each key to the resource's **infoset node and span, unconverted**. A use such as `{StaticResource Accent}` resolves the key (logical parents, then application, then theme; spec §8) and feeds the entry's node through the **target property's** thunks as if it had been written inline. The type check is the existing `set_text` / `set_object`, so a mismatch is reported where the resource is used.

Each use gets its own value; there is no shared instance. For immutable values (brushes, thicknesses, numbers) that is indistinguishable from sharing. The compiled path must behave the same way (emit the value per use, or clone it), so both back ends agree.

A `ControlTemplate` holds a target type and a factory. The [template pass](templates.md) calls that factory for each control before layout. A later change under #84 will let the loader read template content as deferred markup and supply the factory.

`{DynamicResource}` (#113) re-runs the same conversion when the key's signal changes.

### Markup extension contract

Every markup extension, a value provider in [the UI language contract](../spec/dsl.md#8-value-providers), resolves to one of the five inputs above. The loader calls the corresponding property thunk. This document covers `{StaticResource}`, `{x:Null}` and `{x:Static}`. Other extensions follow #31's value providers. `{Binding}` is #96.

## Worked examples

The loader turns on the registry's `access` feature, so every `PropertyInfo::access` is `Some`. It takes the thunks out once per property, `let padding_access = padding.access.expect("the loader turns on the access feature");`, and the steps below write `padding_access` and `background_access` for them.

**Attribute text.** `<Border Padding="4,8"/>`

1. The loader resolves `Border` with `Registry::type_by_name` (or `type_by_rust_path` for a `using:` prefix) and creates the node with `TypeInfo::new`, reporting a type that has none, such as a view's code type used as an element; a code type at the root is built through `TypeInfo::from_view` instead ([code types](ui-class.md#building-it)).
2. It finds `PropertyInfo` `Padding` in `border.properties`.
3. It calls `(padding_access.set_text)(tree, node, "4,8", Precedence::Local)`.
4. The thunk parses a `Thickness` and calls `border.padding.set_at(Local, value)`.

**A `StaticResource` brush.** `<Border Background="{StaticResource Accent}"/>`, with `<SolidColorBrush x:Key="Accent" Color="#3B82F6"/>` in an ancestor's resources.

1. The loader resolves `Accent` to the entry's node: an `Object` of type `SolidColorBrush`.
2. It builds that object as it would inline (`TypeInfo::new`, then its members through their own thunks).
3. It calls `(background_access.set_object)(tree, border, brush, Precedence::Local)`.
4. The thunk converts the object with `Brush::from_object` ([value objects](value-objects.md)) and sets it.

**A style `Setter`.** `<Style Selector="Border.card"><Setter Property="Padding" Value="12"/></Style>`

1. When the selector matches a `Border`, the style system finds `PropertyInfo` `Padding` on the target type.
2. It calls `(padding_access.set_text)(tree, node, "12", Precedence::StyleSetter)`.
3. A local `Padding` on the same `Border` still wins (#13); when the selector stops matching, it calls `(padding_access.clear)(tree, node, Precedence::StyleSetter)`.

**A type mismatch.** `<Border Background="{StaticResource Gap}"/>`, where `Gap` is an `x:Double`.

1. `Gap`'s node is text (`"8"`), so the loader calls `(background_access.set_text)(…, "8", …)`.
2. `Option<Brush>`'s value type fails to parse `"8"` and returns `ValueError::Parse { expected: "Brush", message }`.
3. The loader reports `view.xaml:3:21: expected Brush, got '8'` at the `{StaticResource Gap}` span, with a note at `Gap`'s definition.

## Proving the compiled path never uses the thunks

There is no loader value type to forbid. The guarantee is that code generated by the XAML compiler calls typed setters directly and never the thunks. A test proves it:

**`compiled_output_has_no_loader_values`** in `crates/artic-xaml-lang/tests/snapshots.rs`
checks the generated Rust for the compiler fixtures and each parser fixture that compiles.
It visits identifiers with `syn` and rejects `PropertyAccess`, `access`, `set_text`, `set_node`,
`set_object`, `set_null`, `set_static`, `with_getter`, `getter`,
`add_child`, `add_children` and `ValueError`. A self-test checks
that the visitor ignores these names in comments and strings.

The fixture `loader_values.xaml` covers attribute text, an attached property, a property
element with text, a child, a content collection, text content and text wrapped in a `Run`.
Its `ToolTip="{x:Null}"` compiles to a direct `set(None)` on the border's tooltip. Its
`Border.Background` contains a linear gradient with two stops. The compiler emits the
gradient inline and builds the stops from an array. The loader stages the objects and calls
`add_children` once for the stops. The fixture `values_objects.xaml` exercises all three
brush types in both back ends.
The fixture `statics.xaml` covers item clones on ordinary, grouped and attached properties.

## Open questions

- **Binary size.** Settled: `UI_TYPES` keeps the descriptors alive, so every property's thunks were compiled into every binary, release builds included. In the `hello` example's release build they took 502,208 bytes of 28,268,584 (1.8%), 279,424 bytes once stripped (1.3%). The derive now wraps them in `__private::access!`, which gives `Some` only with the registry's `access` feature, as `literal!` does with `literals`: a build without a runtime loader keeps none, and `PropertyInfo::access` is `None`.
- **Value objects.** Settled by the [value objects design](value-objects.md): values are staged through `TypeInfo::new` and converted with `FromUiObject`, which made `set_object` always present.
- **Attached property storage.** Settled: an attached property's access writes the node's attached value of the owner's key, artic-core's `UiTree::attached_property`, which creates it the first time, or the node's field that shares the key, as `TextElement.FontSize` lands in a `TextBlock`'s `TextFormat`. Its `clear` stores nothing on a node that never held the value. Whether a node may hold the property at all (`AttachedTarget::ChildrenOfOwner`) is checked on the view, by `artic_view::check`, before a loader writes it. `cargo bench -p artic-controls --bench loader` times the attached writes too.
