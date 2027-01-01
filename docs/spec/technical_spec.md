# artic — Technical Specification

Sep 23, 2026 · @Mariano

This revision applies the v1 planning decisions D1 to D31 recorded in issue #1. Decision IDs appear next to the text they changed. Work is tracked in the milestones M0 to M10 (§13).

## 1. Overview and locked decisions

A cross-platform desktop, mobile and web UI framework where views are written in XAML (a defined subset of [MS-XAML 2012](https://learn.microsoft.com/en-us/openspecs/microsoft_domain_specific_languages/MS-MSDLLP/69a08c4f-e943-4729-be0d-1b33d4ad967e) with an Avalonia-style vocabulary) and all logic is Rust. **The framework is named artic (artic.rs); crates are prefixed artic-**. XAML is artic's first UI language. The layers below it don't depend on it or name it, and [the UI language contract](dsl.md) states what any other language follows.

### Goals

- XAML that a WPF/Avalonia developer can read and mostly write without retraining.
- Rust-native, not .NET-on-Rust: composition and traits instead of class hierarchies, generics and concrete enums instead of `dyn Any`, std traits (`FromStr`, `TryFrom`, `Result`) instead of framework-specific converter and exception APIs, tree ids instead of shared mutable references. For a standard type whose `FromStr` artic cannot change, `Written::from_text` can accept the UI spelling. Only `bool` uses this exception. String-keyed lookup exists only where a UI language needs it, in the runtime loader (`view-loader`, which `xaml-runtime` turns on and hot reload builds on).
- Same pixels on Windows, macOS, Linux, iOS, Android and the web via one scene model, drawn by vello on the GPU; in browsers without WebGPU, `vello_gpu` on WebGL2 draws the same scene within the golden tests' tolerance, with its own goldens where it differs (#462); layouts adapt to screen class and input mode, not to OS.
- The same app crate runs in a browser (D29, reversing D24): app-facing APIs never name `wgpu`, `vello`, `vello_gpu`, `skia-safe`, `winit` or `web-sys` types, the app entry point works on hosts whose event loop cannot block, services that are async on the web (clipboard reads, file dialogs, asset loading) are async on every target, a picked file is a portable handle rather than a path, and the app-facing crates are checked against `wasm32-unknown-unknown` in CI.
- Compiled XAML for release (type-checked, zero parse cost at startup) and interpreted XAML in development (hot reload).
- Fine-grained reactivity underneath; MVVM ergonomics (observable view-models, `{Binding}`) on top.

### Non-goals for v1

- Native-looking widgets. Controls are templated and drawn by the framework; one default theme ships.
- Full MS-XAML conformance. Unsupported constructs are listed in §4 and produce compile errors, not silent behavior.
- DataGrid, TreeView, Menu bar controls, dialogs, `SplitView`, `Expander` (v2). A Rust-only view API (views built in code without XAML) is v2, but v1 must not preclude it: the control structs and `Property<T>` fields are the API. The v2 API is a builder (`Button::new().content("Hi").on_click(...)`); in v1 the derive already generates the builder methods and the XAML compiler emits builder calls (D8).
- CSS-syntax stylesheets (v2). v1 styles are written in XAML or with the builder API; a later CSS-syntax front end compiles to the same `Style`/`Setter` model, so v1 must keep that model independent of XAML syntax (§8, D28).

### Locked decisions

| Area | Decision |
| --- | --- |
| XAML dialect | MS-XAML 2012 syntax; Avalonia-style vocabulary and CSS-like selectors |
| Rendering | Behind a `Renderer` trait any adapter crate can implement; v1 ships `artic-vello` (`vello` on `wgpu`) and, for browsers without WebGPU, `artic-vello-webgl` (`vello_gpu` on WebGL2) (D29) |
| Windowing | Behind a `Host` trait any adapter crate can implement; v1 ships `artic-winit` on the five native targets and `artic-web` in browsers (D29); mobile lifecycle (suspend/resume, surface loss, safe areas) is part of that trait |
| UI language | Pluggable, like the host and the renderer: a language builds the tree through the registry, following [the contract](dsl.md); v1 ships XAML. No crate below a language names it (#305) |
| Platforms v1 | Windows 10+, macOS 12+, Linux (X11 + Wayland), iOS 15+, Android 8+ (API 26) with Vulkan 1.1, and the current releases of Chrome, Edge, Firefox and Safari on desktop and mobile (WebGPU where the browser has it, WebGL2 elsewhere); one app crate, one binary per target |
| XAML loading | Both: build-time compiler (`build.rs`) and runtime loader, both driven by one generated type registry. The loader ships in release only with the opt-in `xaml-runtime` feature (D23) |
| Reactivity | Signals (fine-grained, synchronous, glitch-free) as the primitive and public API; `#[derive(ViewModel)]` and typed `{Binding}` on top, with no reflection in any build (D1, D6) |
| Styling | Avalonia-style selectors (`Button.primary:pointerover > TextBlock`) with `Setter`s, matching exact Rust types; no WPF triggers (D3) |
| Default theme | `artic-theme` (`<ArticTheme/>`): token based, with color, spacing, radius, shadow and type scales (D18) |
| Control set v1 | Panels, TextBlock, TextBox, Button, ToggleButton, CheckBox, RadioButton, Slider, ScrollViewer, ItemsControl, ListBox, ComboBox, TabControl, Border, Image, ContentControl, page-stack navigation (D7) |
| Events | Both `x:Class` code-behind handlers and MVVM commands/bindings |
| Async | Runtime-agnostic: framework owns a single-threaded UI executor; `spawn_blocking`/background work goes to whatever the app chooses |
| Accessibility | `accesskit` from day one; every visible control exposes a node (desktop adapter in M1, web DOM adapter in M8, mobile in M9, D10) |
| Tooling | `cargo artic` CLI and the `artic-lsp` language server with a VS Code extension, both working from Rust source without a build (D21, D22) |
| License | `MIT OR Apache-2.0` (D13) |
| Minimum Rust | Stable, edition 2024 |

## 2. Architecture and crate layout

The framework is a Cargo workspace of layered crates; each layer depends only on the ones below it, and the XAML pipeline sits beside the runtime, not inside it.

```mermaid
flowchart BT
  L0["Layer 0: artic-core, artic-diagnostics, artic-ident, artic-test-fonts"]
  L1["Layer 1: artic-macros, artic-registry, artic-i18n, artic-xaml"]
  L2["Layer 2: artic-layout, artic-style, artic-view"]
  L3["Layer 3: artic-render, artic-text, artic-view-compiler, artic-view-loader, artic-xaml-lang"]
  L4["Layer 4: artic-element, artic-vello, artic-lsp"]
  L5["Layer 5: artic-controls, artic-platform, artic-cli"]
  L6["Layer 6: artic-theme, artic-test, artic-winit"]
  L7["Layer 7: artic"]
  L0 --> L1 --> L2 --> L3 --> L4 --> L5 --> L6 --> L7
```

Each layer builds on the ones below it. The exact dependency edges and the rules behind them (for example, `artic-controls` never depends on `artic-platform`) are in [docs/architecture.md](../architecture.md). The app crate depends on the compiler only as a build-dependency.

| Crate | Responsibility | Key public types |
| --- | --- | --- |
| `artic-core` | Signals, effects, `Property<T>`, styled-property metadata, visual/logical tree, `Object` trait, resources, dispatcher, text editor | `Signal`, `effect`, `Property`, `Node`, `UiTree`, `Dispatcher`, `TextEditor` |
| `artic-registry` | Type descriptors any UI language uses: type name → constructor, properties, content, attached properties, events, value providers; a type's namespace is its crate | `TypeInfo`, `PropertyInfo`, `Registry`, `Lookup` |
| `artic-macros` | `#[derive(UiType)]`, `#[element]`, `#[derive(UiProperties)]`, `#[derive(UiEnum)]`, `#[derive(ViewModel)]`, `#[ui_class]` | proc macros |
| `artic-diagnostics` | Source files, spans and diagnostics every UI language reports through | `SourceMap`, `Span`, `Diagnostic` |
| `artic-ident` | Rust identifier rules the code generators share: case conversions, keywords, and how a name is written as an identifier | `rust_identifier()`, `snake_case()`, `screaming_snake_case()`, `pascal_case()`, `is_identifier()`, `is_keyword()`, `is_path_keyword()` |
| `artic-view` | The view every UI language reads its files into (`Document`), the checks on it, and the trait a language implements | `Document`, `check()`, `CheckedView`, `Language` |
| `artic-xaml` | Parser: XML → XAML Infoset (MS-XAML §5), markup-extension grammar | `XamlDocument`, `XamlNode`, `MarkupExtensionAst` |
| `artic-view-compiler` | Checked view → Rust source for any UI language (`build.rs` API), reached through the facade's `view-compiler` feature | `compile_str()`, `compile_dir()`, `CratePaths`, `Extension` |
| `artic-view-loader` | Checked view → live object tree at run time for any UI language, through the registry's property access | `load()`, `check()`, `Checked`, `LoadedView`, `Names` |
| `artic-xaml-lang` | XAML as a UI language: infoset → `Document`, reached through the facade's `xaml-compiler` feature | `Xaml` |
| `artic-xaml-macros` (planned) | `xaml!`: a view written inline in XAML, compiled like a `.xaml` file. It sits beside the XAML compiler, so no generic crate names XAML | proc macro |
| `artic-layout` | Measure/arrange protocol, invalidation; the text values layout and renderers share, and the `TextEngine` seam | `Layoutable`, `MeasureCx`, `ArrangeCx`, `LayoutManager`, `Size`, `Rect`, `Thickness`, `TextEngine`, `FontFamily`, `TextStyle`, `Paragraph` |
| `artic-element` | The `Element` trait and its render, hit-test, event and accessibility contexts, the property groups every control has, routed events and gesture recognizers. Shared by controls and the platform host (D25) | `Element`, `Layout`, `RenderCx`, `EventCx`, `AccessCx`, `RoutedEvent` |
| `artic-controls` | Templated controls, primitives, panels, default `ControlTemplate`s | `Button`, `TextBox`, `ItemsControl`, … |
| `artic-style` | Selector parser and matcher, `Style`, `Setter`, pseudo-classes, resource dictionaries, theme switching | `Selector`, `Style`, `ResourceDictionary` |
| `artic-render` | `Renderer` trait, scene graph (display list), `Target`. No backend dependencies | `Renderer`, `Scene`, `Target`, `DrawingContext` |
| `artic-text` | Text shaping and line breaking via `parley`, system fonts via `fontique` | `Engine` |
| `artic-platform` | `Host`, `AppHandler` and `HostContext` with its capabilities, `artic_platform::run(host, runner)`, which the facade's `artic::run(host, renderer, app)` calls ([facade design](../design/facade.md)), frame pipeline (with facade-registered hooks). No backend dependencies | `Host`, `AppHandler`, `HostContext`, `SurfaceInfo` |
| `artic-launch` | Desktop entry on Windows, macOS and Linux | `run`, `#[artic_launch::main]` |
| `artic-winit` | Adapter: the desktop and mobile `Host` on `winit`, with `muda`, `rfd`, `arboard`, `accesskit_winit` | `Host` |
| `artic-vello` | Adapter: the default `Renderer`, `vello` on `wgpu` | `Renderer` |
| `artic-web` (planned) | Adapter: the browser `Host` on `web-sys`: a canvas surface, DOM input, a hidden text agent for IME, the clipboard, history, and the DOM accessibility adapter (its crate is open, #466) | `Host` |
| `artic-vello-webgl` (planned) | Adapter: a `Renderer` on `vello_gpu`'s WebGL2 backend; the web fallback when the browser has no usable WebGPU | `Renderer` |
| `artic` | Facade re-exporting the public API with feature flags (`xaml`, `view-compiler`, `view-loader`, `xaml-compiler`, `xaml-runtime`, `xaml-hot-reload`, whose view file watcher is `HotReload`, which swaps reloaded views in place) | `App`, `run`, the items an app's code writes, `prelude`, `view::compile_dir`, `view::Extension`, `xaml::namespaces`, `xaml::compile_dir`, `xaml::Loader`, `xaml::HotReload`, `xaml::hot_reload!` |
| `artic-theme` | Default theme: token dictionaries (light, dark, touch density) and the default `ControlTemplate` for every v1 control (D18) | `ArticTheme` |
| `artic-i18n` | Optional fluent-rs implementation of the `Localizer` trait (D6) | `FluentLocalizer` |
| `artic-test` | Dev-dependency test utilities: `TestHost`, headless tree helpers, tree serializer (D14) | `TestHost` |
| `artic-test-fonts` | The test font's files and license as byte constants, with no dependencies, so `artic-text`'s tests and `artic-test` share one copy | `REGULAR`, `BOLD` |
| `artic-cli` | `cargo-artic` binary: `check`, `new`, `schema`, `inspect`, `ios`, `android`, `web`, `lsp` (D15) | CLI |
| `artic-lsp` | Language server: source-based type index, diagnostics, completion, hover, navigation, formatting, rename (D21, D22) | `Server` |

### Seams

An app picks three things. Each sits behind an interface no layer below it knows the other side of.

| Seam | Interface | v1 |
| --- | --- | --- |
| Host | `Host` in `artic-platform` | `artic-winit`, `artic-web` (planned) |
| Renderer | `Renderer` in `artic-render` | `artic-vello`, `artic-vello-webgl` (planned) |
| UI language | `Document` and `Language` in `artic-view`, over the registry and the tree, as [the contract](dsl.md) states | XAML: `artic-xaml`, `artic-xaml-lang` |

### Object model in one paragraph

Every UI element is a Rust struct stored in a generational arena (`UiTree`) and referenced by a `NodeId`; there is no `Rc<RefCell<>>` in the tree. Element structs implement the `Object` trait (registry lookup, property bag access) and `Element` (layout, render, input). Properties are `Property<T>` fields (§6) whose values are signals, so a binding, a style setter, and a direct set all write through the same path and invalidate the same dependents.

### Frame pipeline

```mermaid
flowchart LR
  E[platform events] --> D[Dispatcher<br/>run tasks + effects]
  D --> S[Style pass<br/>dirty selectors]
  S --> M[Measure/Arrange<br/>dirty subtrees]
  M --> L[Lifecycle events<br/>Loaded, SizeChanged]
  L --> A[accesskit update]
  A --> R[Build Scene<br/>retained per node]
  R --> V[vello render]
```

A frame runs only when its surface is marked, such as by a dirty node, a surface the host reports (opened, resized, rescaled or resumed) or the renderer loses, a hook that wants a frame, or a screen reader's request. Otherwise nothing is measured or recorded: a redraw the OS asks for renders the last scene again, and the loop waits on the OS event queue. Within a frame, layout and the scene build work only on what changed. After layout the frame raises `Loaded` for nodes laid out for the first time and `SizeChanged` for nodes whose size changed, and lays out again while their handlers change the tree ([lifecycle events design](../design/lifecycle-events.md)). While a screen reader reads the window, the accesskit update walks the visible nodes to compare their child lists, and calls `accessibility()` only on nodes that may have changed: a new or newly shown node, a render-dirty node, a node layout resized or gave a new result, a moved node, and the surface after a scale change; every node when a screen reader asks for the whole tree.

## 3. Type system and registry

UI languages name types and properties by string; Rust doesn't. Derives and attributes generate the registry. At build time the compiler turns each lookup into a direct, typed Rust call. Only a language's runtime loader keeps string keys alive when the app runs. [The UI language contract](dsl.md) states how a language uses it.

### Declaring a UI type

```rust,ignore
#[element]                                       // adds the four property groups, flattened, and derive(UiType)
#[derive(Debug)]
pub struct Border {
    #[ui(content)] pub child: Child,                 // the tree holds the child; the field marks it
    #[ui(affects = layout)] pub padding: Property<Thickness>,
    #[ui(affects = layout | render)] pub border_thickness: Property<Thickness>,
    #[ui(affects = render)] pub background: Property<Option<Brush>>,
    #[ui(affects = render)] pub border_brush: Property<Option<Brush>>,
    #[ui(affects = render)] pub corner_radius: Property<CornerRadius>,
    #[ui(affects = render)] pub box_shadow: Property<Option<BoxShadow>>,
}
```

The derive emits a `TypeInfo` static and registers it with `linkme` (distributed slice) so the registry is assembled at link time. A type marked `#[ui(unregistered)]` keeps its descriptor and skips registration, so it cannot be a view's code type. The derive also writes the type's `Default` (each property created with its key and default) and `Object` impls, so the struct derives `Debug` but not `Default`. With them come the builder methods: `Border::new()`, one method per property, and `build(tree)`, which returns a `Handle<Border>` ([builder API](../design/builder-api.md)). Field types decide everything: a `Property<T>` is a settable property if `T: Written`, which says how a UI language writes it: as text (`AsText`, parsed through `Written::from_text` with `T: FromStr<Err: Display> + ToRust`), as an object (`AsObject`, a `UiType`: the derive writes the impl, a node type implementing `UiType` by hand adds it with `artic_core::node_type_value!`, and a hand-written value type writes it with `TakesObject`), or as a child (`AsChild`: `NodeId` marks a child slot), looking through `Option`; an `Event<A>` is an event; a `#[ui(flatten)]` field is a property group (`#[derive(UiProperties)]`, such as `Layout`) whose properties are listed as the type's; any other `#[ui]` field must implement `UiCollection` and accepts child elements. `#[ui(content)]` marks the one property or collection field that receives content written inside the element (a flattened group may mark one of its properties instead); a collection field must be it, since children reach a type only through its content, and `#[ui(override_defaults)]` on the struct makes `Default` call the type's `OverrideDefaults` impl after building the fields.

Each property gets its own `PropertyKey` unless `#[ui(key = FONT_SIZE)]` names a shared one; properties that inherit across types share their key. `affects = layout | render` and `inherits` set the metadata of a generated key.

### What the registry records

| Item | Fields | Consumer |
| --- | --- | --- |
| `TypeInfo` | name, Rust path (its first segment is the namespace, `TypeInfo::namespace()`), `new: Option<fn(&mut UiTree) -> NodeId>` (`None` for a type with a `#[ui(required)]` field, such as a view's code type), `from_view: Option<FromView>` (a code type built from its view's named nodes, or every `ViewError`; `Some` only for a code type and with the registry's `access` feature), `rebind_view: Option<RebindView>` (points a node of the code type at another node's named nodes, under the same conditions), content (`ContentInfo`: a property or a collection field), properties, `groups` (flattened property groups such as `Layout`), events, attached properties, `value_provider: Option<&ValueProviderInfo>`, whitespace, `kind` (node or value, from the value objects design) | compiler, loader |
| `StaticInfo` | `rust_path`, `value_type`, `value_type_id: fn() -> TypeId`, `exposed`, and a private getter, filled only with the registry's `access` feature, set by `with_getter` and read through `getter::<V>()` | The compiler emits a clone of the named item. The loader passes its descriptor to `PropertyAccess::set_static`. |
| `PropertyInfo` | name, Rust field path, value type path, `value_type_id: Option<fn() -> TypeId>`, `affects: Layout \| Render`, `inherits`, `nullable`, `access: Option<&PropertyAccess>` (typed thunks found by the property's key, available only with the registry's `access` feature) | The compiler emits `node.field.set(v)` directly. The loader enables `access` and calls its thunks. |
| `AttachedPropertyInfo` | owner, name, value type, `value_type_id: Option<fn() -> TypeId>`, target (`AttachedTarget::ChildrenOfOwner` for `Grid.Row`, `Any` for `Accessibility.Name`), `nullable`, `access: Option<&PropertyAccess>` (thunks that write the attached value under the owner's key, available only with the registry's `access` feature) | The compiler calls the owner's setter. The loader calls the `access` thunks. |
| `EventInfo` | name, args type path; `subscribe: fn(&mut UiTree, NodeId, HandlerId)` comes with event routing (#82) | both |
| `ValueProviderInfo` | positional and named argument schema (the value provider's properties); `expand`, which resolves a value provider in the loader, comes with bindings (#96) | both |

The derive sets `nullable` for an `Option<T>` value on an ordinary or attached property. Both descriptors expose this flag even when the registry's `access` feature is off. A descriptor built by hand defaults to `false` and opts in with `with_nullable()`. The checker rejects null when the flag is false.

For both kinds of property the derive sets `value_type_id` to the identity of `V` for either `V` or `Option<V>`. A hand-built descriptor must opt in with `with_value_type_id(TypeId::of::<V>)` to take a static item. The checker requires an exact match. It uses the declared type name only in diagnostics.

The loader path needs a way to turn a language's text and objects into typed property values. The original `Value` enum with a `Parsed(TypeId, Box<dyn Any>)` variant is rejected (D9). Instead, the derive emits typed thunks per property (`PropertyInfo.access`), whose signatures are type-free and whose bodies call `Written::from_text` (`FromStr` by default) and `Property::set_at`; see [the loader values design](../design/loader-values.md) (M0-19), implemented in M2-01. Values written as object elements (brushes, `RowDefinition`, `KeyBinding`) are value types (`TypeInfo.kind` of `Value`): staged through `TypeInfo::new`, converted into the property's type with `FromUiObject` in the loader and `Into` in compiled code; see [the value objects design](../design/value-objects.md) (M0-31). The compiled path never calls these thunks.

### Rules

1. Type names map 1:1 to Rust types, and lookup is exact and case-sensitive. A type is found by namespace, the crate it's defined in, and name, or by its Rust path; two types of one crate with the same name are ambiguous by name ([contract §2](dsl.md#2-finding-types)).
2. Value types use standard traits. There is no separate converter API. Typed conversions use `TryFrom`. For text, `Written::from_text` calls the type's `FromStr` by default (`Thickness`, `Brush`, `Color`, `GridLength`, `Duration`). `#[derive(UiEnum)]` generates case-insensitive `FromStr` for enums. Rust defines the parser for `bool`, so artic overrides `Written::from_text` for that type to accept `true` and `false` in any ASCII letter case.
3. Property defaults live in `PropertyInfo` and in `Property::<T>::default()`, so a removed style setter reverts correctly.
4. `inherits` marks properties (`FontSize`, `Foreground`, `DataContext`) that flow down the logical tree when unset, and across a template instance's root to the control it was built for. `inherits = f` combines instead: the effective value is `f(own, inherited)`, so `IsEnabled` (`inherits = and`) is false under any disabled ancestor, whatever the element sets.
5. Adding a type from any crate needs only the derive; no registration call.
6. Nothing in the registry is required for a Rust-only view API (v2): the same structs and `Property<T>` fields are the API; a UI language is one front end to them.
7. Attached properties and value providers are declared with the same derive on their owner type (M0-30): `#[ui(attached(name = "Row", ty = usize, target = children))]` on `Grid`, and `#[ui(value_provider(positional(key)))]` on a value provider whose properties are its arguments. An attached value is a `Property<T>` the target node creates on first use, keyed by an `AttachedKey<T>` (`Grid::ROW`), so styles and local values compete as for any property. A public module-level `const` or immutable `static` marked `#[ui_static]` registers its defining Rust path in `UI_STATICS` (D23). Each use clones the value. The compiler and hot reload see every registered item. Only `#[ui_static(expose)]` makes one available through `Loader::load` ([contract §8](dsl.md#8-value-providers)).
8. The registry is assembled with `linkme` distributed slices on native targets; M0-05 verifies them on iOS, Android and with LTO (D11). On wasm, #241 plans `inventory`-style static constructors behind the same macros, which #459 spikes and implements (D29).

### Open question

- [x] Should the registry also carry doc comments and default-value text for an editor/LSP (larger binary, better tooling)? Decided: yes, behind a `registry-docs` feature (D6). The language server reads docs from source (D22).

## 4. XAML language: supported subset of MS-XAML

The parser implements MS-XAML 2012 §5 (XML → XAML Infoset) for the constructs below and rejects everything else with a spanned error. The infoset is the contract between the parser and both back ends.

### Supported

| Construct | Syntax | Notes |
| --- | --- | --- |
| Object element | `<Button/>` | Type from registry via namespace + local name |
| Attribute property | `Width="100"` | Converted with the property type's `FromStr` by default (D9). A `bool` accepts any ASCII letter case, including WPF's `True` and `False`. |
| Property element | `<Button.Content>…</Button.Content>` | Any object as value |
| Content property | `<Button>Click</Button>` | From `#[ui(content)]` |
| Collection content | `<StackPanel><A/><B/></StackPanel>` | Property type implements `UiCollection` |
| Attached property | `Grid.Row="1"`, `<Grid.Row>1</Grid.Row>` | Owner type must declare it; target constraint checked |
| Type-converted text | `Margin="4,8"` | Whitespace/comma grammar per converter |
| Markup extension | `{Binding Path=Name, Mode=TwoWay}` | Grammar from MS-XAML §5.3 incl. escapes `{}` and nesting |
| `x:Name` | `x:Name="submit"` | Generates a typed field in the view's `View`, which a code type holds as `ui` (§9) |
| `x:Key` | on resource children | Required in `ResourceDictionary` unless `x:Type`-keyed styles |
| `x:Class` | root only | Names the `#[ui_class]` struct, which becomes the root element |
| `x:Type` | `{x:Type Button}` | Planned with #84; yields a `TypeInfo` reference |
| `x:Static` | `{x:Static my_controls::sizes::WIDE}` | One registered item by its defining Rust path, as the entire attribute value. The loader requires `#[ui_static(expose)]` (D23). |
| `x:Null` | `ToolTip="{x:Null}"` | Takes no arguments. Sets a local `None` on a nullable property. |
| `x:Uid`, `x:FieldModifier` |  | `x:Uid` is accepted with no meaning yet; `x:FieldModifier` sets a named node's field to `pub` or `pub(crate)` |
| Primitives | `<x:String>`, `<x:Int32>`, `<x:Double>`, `<x:Boolean>` | A primitive must fill a property element. The reader checks its literal, then the property converts the text ([typed literals](dsl.md#9-language-features)). |
| `x:DataType` | on `DataTemplate` and root | Enables compiled bindings (§6) |
| XML comments, CDATA, `xml:space="preserve"` |  | Per MS-XAML whitespace rules |

### Not supported (compile error, with the reason)

The parser's rejection table (`UNSUPPORTED` in `artic-xaml`) holds each construct below that it can detect, with the reason and the suggestion its error shows.

- `x:Code`, `x:Subclass`, `x:Shared`, `x:Arguments`, `x:FactoryMethod`, `x:TypeArguments` (no generics from XAML in v1).
- `x:Reference` (use `ElementName` binding instead).
- WPF `Trigger`, `MultiTrigger`, `DataTrigger`, `MultiDataTrigger`, `EventTrigger` in the artic UI vocabulary (selectors + pseudo-classes replace them); an app's own type of the same name under another namespace is fine.
- `clr-namespace:` prefixes (use `using:`), the Microsoft `x:` namespace URI (use `https://artic.rs/markup`, D19) and the WPF presentation URI (use `https://artic.rs/ui`).
- Any other name in the markup namespace than the supported directives and `x:Type`, `x:Static`, `x:Null` and the primitives.
- Loose-XAML loading of arbitrary Rust types not marked `UiType`.

### Namespaces

- `https://artic.rs/ui`: the default vocabulary (`xmlns="…"`), the crates `artic_element`, `artic_controls` and `artic_render`, mapped by `artic::xaml::namespaces()`.
- `https://artic.rs/markup`: the `x:` language namespace (D19). The directives follow MS-XAML, but the URI is artic's own. The Microsoft URI (`http://schemas.microsoft.com/winfx/2006/xaml`) is rejected with a hint showing the replacement. Editor support comes from the generated XSD and the language server.
- `using:my_crate::views`: maps a Rust module path to a prefix; resolved through the registry's recorded Rust paths. The path starts with the crate name (never `crate::`) and is checked as Rust path syntax by the parser. The back end joins the module and the name into a Rust path and calls `Registry::type_by_rust_path`.
- Any other URI names crates an app or library maps with `NamespaceMap::alias`, such as a control library's own URI. The parser accepts it; a back end reports a URI the namespace map doesn't know.
- Prefixes follow XML scoping: a declaration applies to its whole element (even names written before it) and its descendants, and an inner declaration shadows an outer one. The `xml` prefix is always bound. The WPF presentation URI and `clr-namespace:` are rejected with the artic form as a hint.

### Infoset shape

```rust,ignore
pub struct XamlDocument { source: SourceId, root: XamlNode }          // root is always an Object
pub enum XamlNode {
    Object { ty: TypeRef, members: Vec<Member>, namespaces: Vec<NamespaceDecl>, span: Span },
    Value  { text: String, raw: String, span: Span },  // untyped text, converted later; raw keeps whitespace as written
    MarkupExtension { ty: TypeRef, positional: Vec<XamlNode>, named: Vec<Member>, span: Span },
}
pub struct Member { key: MemberKey, value: Vec<XamlNode>, span: Span }
pub enum MemberKey { Property(String), Attached { owner: TypeRef, name: String }, Directive(Directive), Content, Items }
pub struct TypeRef { prefix: Option<String>, name: String, namespace: XamlNamespace, span: Span }
pub enum XamlNamespace { Markup, Uri(String), Using(String) }
pub struct NamespaceDecl { prefix: Option<String>, uri: String, span: Span }
```

An object's members are its attributes in order, then its property elements in order, then everything written directly inside it (text, CDATA and child objects, in document order) as one `Content` member. An attribute value that starts with `{` is a `MarkupExtension`, unless it starts with the `{}` escape; its named arguments are `Member`s, since each sets a property of the extension. The parser never emits `Items`: whether content fills a collection depends on the registry, so the back ends decide. Each text value holds two forms: `raw`, its text as written with entities decoded, and `text`, the same text after the [whitespace rules](#whitespace), which the parser applies. The parser reads XML with `xmlparser`, a tokenizer that reports byte spans; it rejects DTDs.

The parser resolves each type reference's prefix to its `XamlNamespace` (element types, attached property owners and markup extension names alike) and keeps the prefix as written for tooling. A dotted member, `Owner.Name` as an attribute or a property element, is always `Attached`: when `Owner` resolves to the element's own type, a back end reads it as an attached property if the type has one by that name and no property of its own by it, as `Grid.Row` on a grid in a grid, and as the element's own member otherwise, as `<Border.Background>`; any other owner makes it attached. Directives are attributes whose prefix resolves to `Markup`. Resolving `TypeRef { namespace, name }` to a Rust type against the registry is the first step of each back end, so parser tests need no registry.

### Whitespace

MS-XAML default, applied by the parser to text inside elements: whitespace is XML's (space, tab, CR, LF; a non-breaking space is content), runs collapse to one space, an element's content is trimmed at its start and end tags only (so text beside a child element keeps that space), and whitespace-only text between elements adds nothing. `xml:space="preserve"` keeps text as written in its subtree and `xml:space="default"` restores the rules; the parser consumes the attribute.

Each text `Value` keeps both forms: `text` after these rules (empty for whitespace-only text, which is kept rather than dropped) and `raw` as written. Types marked `#[ui(whitespace = "significant")]` (`TextBlock`, `Bold`, `Italic`) keep whitespace-only text between two child elements as one space, so `<Run>Hello</Run> <Run>world</Run>` reads "Hello world" and markup split over lines reads as words with spaces; other text follows the rules above, as WPF does. `xml:space="preserve"` keeps a text's line breaks and spaces as written. The back ends decide, since the parser has no registry; text inside a `TextBlock`, `Bold` or `Italic` becomes a `Run`. Attribute values only get XML's attribute normalization. Each type's `Written::from_text` decides whether to trim them. Line breaks between East Asian characters are not removed (unlike MS-XAML); they become a space like any other.

### Example view

```xml
<UserControl xmlns="https://artic.rs/ui"
             xmlns:x="https://artic.rs/markup"
             x:Class="app::views::login::LoginView"
             x:DataType="app::vm::LoginVm">
  <UserControl.Resources>
    <SolidColorBrush x:Key="Accent" Color="#3B82F6"/>
  </UserControl.Resources>
  <StackPanel Spacing="8" Margin="16">
    <TextBox x:Name="email" Text="{Binding Email, Mode=TwoWay}" Placeholder="Email"/>
    <Button Classes="primary" Content="Sign in"
            Command="{Binding SignIn}" Click="on_click"/>
  </StackPanel>
</UserControl>
```

## 5. XAML pipeline: compiler, runtime loader, hot reload

The compiler and runtime loader share one parser and infoset. The conformance suite (§13) compares the serialized trees of fixtures that resolve and the rendered diagnostics of fixtures that fail. The fixture app's views exercise code types through both back ends. A fixture naming a code type that no linked crate declares is listed as skipped.

```mermaid
flowchart LR
  X[.xaml file] --> P[artic-xaml parser]
  P --> I[XAML Infoset]
  I --> C[Compiler<br/>build.rs]
  I --> L[Runtime loader]
  C --> RS[generated .rs<br/>direct calls, typed bindings]
  L --> OT[object tree via registry]
  RS --> OT2[object tree]
```

### Build-time compiler (release path)

1. `build.rs` calls `artic::xaml::compile_dir("src/views", &namespaces)` (the facade's `xaml-compiler` feature), with the namespace map from `artic::xaml::namespaces()` and the app's own aliases; `artic-xaml-lang` reads each file and `artic-view-compiler` writes it as Rust, so every `.xaml` becomes a `.rs` file at its path in the crate under `$OUT_DIR/views/`, such as `$OUT_DIR/views/src/views/login.rs`, which the `#[ui_class]` macro (#52) includes with `include!`.
2. Type and property names resolve against the registry of all dependency crates. Because the registry is link-time, the compiler runs in a build script that links `artic-controls` and the app's own control crates as build-dependencies.
3. Output is plain Rust in the [builder shape](../design/builder-api.md): `let sign_in = Button::new().content("Sign in").build(tree);`, one statement per element, children before their parents. No string lookups survive to runtime.
4. Bindings compile to typed closures (`|vm: &LoginVm| vm.email.get()`) over the `x:DataType` in scope, whether declared, inherited or inferred (§6, D2). A binding with no resolvable `x:DataType` is a compile error that names the attribute to add and where. Unknown property on a known `x:DataType` is a compile error. There is no reflective fallback (D1).
5. Generated code is deterministic and gitignored. Diagnostics point at the `.xaml` line and column, so `cargo build` errors read like rustc's: `` src/views/login.xaml:12:9: error: `Button` has no property `Foo` ``, with the line and a caret under it, every view's errors in one build. In the generated code, a `// src/views/login.xaml:12:9` comment above each element's statements leads a rustc error there back to the view.

### Runtime loader (dev path)

The loader is `artic::xaml::Loader`, which the facade's `xaml-runtime` feature adds: `artic-xaml-lang` reads the file and `artic-view-loader` builds it, so XAML only composes the neutral loader. Bindings and handlers are planned (M2); steps 2 and 3 describe them as designed, and the next section says which part of hot reload exists.

1. `Loader::new(namespaces: NamespaceMap) -> Result<Loader, RegistryError>` builds the registry of the linked types and static items once and keeps it for every load, so an app never sees it. `loader.load(&mut tree, &sources, file) -> Result<LoadedView, Diagnostics>` checks the view as the compiler does, constructs each object via `TypeInfo::new`, and sets each property through the typed thunks the registry records for it, which convert text through `Written::from_text` (D9; [loader values design](../design/loader-values.md)). Its diagnostics use the compiler's wording and render as `file:line:col` with the same `sources`. The checker and loader share one limit of `max_errors` reported problems per file. A summary counts any problems they omit. When a fatal parse error displaces earlier errors, their summary comes just before the fatal error. A failed load leaves the tree as it was. A loaded view holds its `root` and its `names`: the node of each `x:Name`, in build order, looked up as the view writes it (`view.names.get("Email")`). `load` refuses a view that declares `x:Class`. Use `loader.load_as::<T>(&mut tree, &sources, file)` when the app expects the code type `T`. The loader checks that the file names exactly that type before looking up the code type or building any node. It creates every element except the root and sets its values, then builds the code type in the root's place through its descriptor's `from_view`, which fills `ui` from the named nodes. After setting the root's attributes, the loader links every element's children, parents first, using the code type's content for the root. The loaded view holds the code type's descriptor in `code_type`. A code type that isn't linked into the app, an `x:Class` naming a type that isn't a view's code type, and an `x:Name` its compiled view has that the file no longer writes or writes on another type, are reported in the same call; when the file names the expected code type but it cannot be built, the root element's attributes are still checked, on a node of its own type that the loader frees.
2. Bindings resolve at bind time through the accessor tables generated by `#[derive(ViewModel)]` (§6). Same semantics and the same `x:DataType` rules as the compiled path, slower (D1).
3. Event handlers named in XAML (`Click="on_click"`) resolve through a handler table the `#[ui_class]` macro generates (`fn __handler(name: &str) -> Option<HandlerFn>`), so code-behind still works in interpreted mode.
4. Also the path for XAML that did not exist at build time (user skins, server-driven screens, data-only plugin UIs) when the opt-in `xaml-runtime` feature is on (D23). Apps without the feature pay nothing. The loader accepts untrusted input and enforces limits on source bytes, element count, element depth, attributes per element, markup extension depth, decoded namespace bytes and diagnostics (#72). Apps can use `Loader::read_file` to enforce the byte limit as they read, before adding the text to the source map. Each file can contain up to 4,096 XML elements by default, including the root and property elements. Markup extensions will count toward this limit when they build nodes (#105). A loaded file can name element types registered for markup, through a namespace URI or `using:`. Only the caller can select a code type for a load (#72). The planned `{x:Type}` extension (#84) can name registered types, and `{x:Static}` can name only items marked `#[ui_static(expose)]` (#62). The loader keeps the registry's default `StaticReach::Exposed`. A hidden item and a missing item give the same error. A static item creates no node and adds nothing to the element count. Planned bindings can reach only view-models marked `#[view_model(expose)]` and their `pub` members (#105). Resource dictionaries and images named by a view will have their own limits (#111 and #71).

### Hot reload

- Hot reload uses the default `artic::xaml::Limits` except for `max_errors`, which is 20, the overlay's budget for one file. This applies even if the compiler used higher limits. A file over the limit during the initial scan leaves the view on its compiled `build`. When a load or a save exceeds a limit, `on_reload` receives the problem. New views use their compiled `build` and live views stay unchanged.
- With `--features xaml-hot-reload`, the app watches its `views/` directory (`notify` crate): the folder its build script compiled, whose absolute path `compile_dir` hands the app as `ARTIC_VIEWS_DIR`, or warns at build time instead when that path isn't UTF-8. An app starts `artic::xaml::HotReload` once, with `artic::xaml::hot_reload!(namespaces, on_reload)` in its build closure before it creates a view. Without the feature the macro evaluates only `namespaces`. The call needs the facade's `xaml` feature on the app's normal `artic` dependency in every build, since under Cargo's resolver 2 or later (the default from edition 2021) its build-dependency's features don't reach the app's code, and `xaml` alone adds no runtime loader (D23); an app turns `xaml-hot-reload` on for development, as through a feature of its own. The runner of the app whose build closure started the service ends it when the runner drops, or ends any service that replaced it while that app ran; if the build closure panics, the service ends as the panic leaves `artic::run`. One started while an app runs that replaces none of those, as by an event handler of an app whose build closure started none, is held by no runner: it lasts until a later start replaces it. One started outside any app, as in `main` before `artic::run`, is held by the runner of the next app run on the thread. One app runs at a time in the process: `artic::run` called while another app's runner lives, on any thread, returns `Error::WakeTaken` before its build closure runs, so the refused app starts no hot reload and takes no hold, and the live app's service stays with its runner (§11). In an app built without debug assertions the macro evaluates only `namespaces` and embeds no views path.
- `HotReload::start` watches files only if the facade has debug assertions enabled. A release build with `xaml-hot-reload` omits the watcher and overlay unless the facade's `testing` feature is also on. Tests and benchmarks can use `testing::start` to watch files in that build.
- Views are keyed by code type, not by file. A code type's generated `create` asks only for a view of its type, with its compiled `build` to fall back on, so nothing generic, neither `artic-element`'s `create_view` nor the `create` that `#[ui_class]` writes, names a file, a folder or an extension. The XAML hot reload service is the one layer that knows a view is a file. A view is a `.xaml` path under the folder, where the start scan or the watcher found it, so a removed link is a removed view. Like the view compiler, neither follows a link to a folder under it, so a view reached only through one isn't watched and builds compiled; a link to a file is a view, and the folder itself may be reached through a link. On Linux, Android, macOS and Windows a save to a linked file outside the folder doesn't hot reload, since the OS reports it against the file's own folder, which isn't watched; creating or replacing the link reloads it, and removing it removes the view. Paths that resolve to the same file share one mapping and one overlay entry. The service loads the file once per batch. At start it reads each `.xaml` file under the folder once and maps the code type its `x:Class` names to the file, and it maps each file again whenever it loads it. `create` builds a code type from the file that names it, through the loader, and through its compiled `build` when no file names it, when its load fails (which `on_reload` hears of), or when two files name it: the service then warns, naming both, and builds it compiled until one of them changes or goes.
- The watcher thread holds only paths. Each burst of writes to a `.xaml` file, once 100 ms pass with no other write to it, is sent to the service through a channel the service owns, and the thread posts a task with `Dispatcher::post` that only wakes the UI thread, when nothing it sent waits there yet, so a burst of files wakes it once; the runner's after-drain hook then takes what the channel holds, loads each file on the UI thread, swaps the views it changes in place (below), and hands `on_reload` a `Reload`: the file, its own `SourceMap`, and the views swapped or the capped report of problems. A folder created or renamed under the folder waits the same way, and once 100 ms pass with no other event naming it, counts every `.xaml` file under it as written, since the watcher names only the folder, but for a file that waits on writes the watcher reported for it or for a folder above it, which loads once they stop, so each burst still loads it once; scanned then, it holds the files written into it before the watcher watched it, as on Linux, whose watcher (inotify) watches a new folder only after reporting it. When the watcher asks for a rescan, as once the OS's queue of its events overflowed and saves were lost, on Linux and Android the thread sends a request to watch the folder again at once, which the hook answers on the UI thread before it loads, since their watcher (inotify) watches each folder on its own and a subfolder made meanwhile may be unwatched, and a failure to watch it is logged as a warning (elsewhere the watcher covers the whole tree, and watching again would only restart it); then every `.xaml` file under the folder counts as written, so each loads once more and maps its code type again, and a code type whose file no longer names it, or is gone, builds compiled. What a service's watcher thread sent goes with the service when hot reload stops or starts again: a wake it posted finds the next service's channel empty, so a save sent before a restart doesn't load in the new service. A failed load leaves no node in the tree. A save that makes a file name another registered code type loads as what the file builds now, swapping that type's live views, and the file moves to it in the map; a save that leaves no `x:Class` drops the file from the map, and one that leaves the file unreadable, or naming a type the registry doesn't hold, keeps it, so each `create` of its code type reports the problem to `on_reload` and builds compiled. Each load is logged at debug level (`log` crate) with the file and its time, and an error the watcher reports is logged as a warning that hot reload may have missed changes.
- A reload swaps the views it changes in place. While it runs, the service records the root of each view `create` builds, from its file or compiled, by code type, dropping ids that no longer name a view of that type in the tree. A saved file whose code type has live views, and which is the one file that names that type, is built into each of them. Before its first change, the loader's `build_into` checks every view it swaps and builds one copy of the file, from the same read, on a fresh node of the code type for each of them, so each view gets its own copy; it then swaps the views in turn. Each view must be in the tree, have that code type with `TypeInfo::rebind_view`, and have matching logical and visual children. If the file or a view fails, no view changes and `on_reload` gets up to `max_errors` problems with the file and a summary of any others. If a view fails its check, its reason follows the report, including any summary, for at most `max_errors + 2` entries. When the checks pass, `UiTree::free` frees each view's content and every node reachable from it through child links of either tree, detaching each freed node from any surviving parent outside the view. The fresh content moves under the view's node through the code type's content, the node's named handles (`ui`) are pointed at the new nodes through `TypeInfo::rebind_view`, the root's attributes are set on it again, and the fresh node is freed. Before any swap, the loader leaves out a view that the swap of another view of its type frees, one code put anywhere under that view in either tree in any mix (the nodes `UiTree::subtree` reaches from that view's children, which `free` frees). The loader returns only the views it swapped, so every root listed is live. After a swap that succeeds, the service logs each view left out at debug level. A file with no code type, one that another file also names, or one whose code type has no live view swaps nothing. In each case the service builds the file to find its problems, then frees the root. The service owns every node: `on_reload` hears the roots swapped (`Reload::result`), and frees nothing. A swap keeps each view's node, so the handle `create` returned, its place in its parent and its siblings' ids, the code type's own fields, and the values set on it from outside the file, but for those the file's root sets; a value the old file set on the root that the new one no longer sets keeps its old value until a restart. It rebuilds every node inside the view, so text, children or handlers that code set on them after `create` are gone, and the roots in `Reload::result` are the app's hook to set them again. A view at the tree's root swaps too: an application's windows are new nodes, so the runner closes the old ones and opens new ones. Nothing new marks the frame: the moved and freed children mark the view dirty, and the runner requests frames after its after-drain hook. A view built before hot reload started, or restarted, isn't recorded and doesn't swap. A node id names no tree. If an id from another tree names a live view of the same code type in the app's tree, it counts as that view, which is recorded once. The service drops ids that are missing or name another type in the app's tree, so those ids cannot cause a reload to fail. Still to come: the view-model (`DataContext`) surviving a reload (#94) and focus and scroll restore (#100).
- If a load fails, a new view uses its compiled `build` and live views stay interactive. The app's `on_reload` receives the loader's capped report for that file. After processing pending reloads and their callbacks, the runner updates each window's overlay from the current service. The overlay shows the last saved file that still fails in full, with all headlines in report order, including any summary. A failed save takes priority over a failed `create`. If only creates have failed, the file whose first failure was most recent appears in full. Another `create` refreshes its report without changing its place. It then shows the first headline from each of up to four other failing files in path order. If any failing files remain, the last line counts the files left out. When the first file loads successfully, the same rule picks its replacement. Headlines can wrap. The overlay takes no focus or pointer input. Its accesskit role is `Alert` and its accessible name is the displayed text.
- The service groups and sorts failures by resolved path, falling back to the reported path if resolution fails. A successful load clears that file's entry. Removal alone schedules no load. A pending reload of a missing file clears any entry matching its path without calling `on_reload`. If a link disappears, its target's entry can remain until that target loads successfully or hot reload restarts. The overlay disappears when the current service has no failures.
- Reload is view-scoped, not tree-scoped: parent state (navigation, other views) is untouched.
- Rust logic changes still require a rebuild; the design does not attempt code hot-swapping.
- Styles in a reloaded `ResourceDictionary` re-run the style pass on the whole window (cheap; selectors are indexed).

### Choosing the path

| Build | Views | Bindings | Hot reload |
| --- | --- | --- | --- |
| `cargo run` (debug, default features) | compiled | typed | off |
| `cargo run --features xaml-hot-reload` | interpreted for files under watch; compiled fallback | accessor tables, all view-models | on |
| `cargo build --release` | compiled | typed | off, with `xaml-hot-reload` too (debug builds only); `xaml-runtime` can still load external files, binding only to exposed view-models |

### Open questions

- [x] Should debug builds default to interpreted XAML so hot reload is on with no flag? Decided: no. Debug behavior stays identical to release unless asked, to avoid "works in dev only" bugs (D6).
- [x] Compiler as a `build.rs` library only, or also a `cargo artic check` subcommand for editor diagnostics? Decided: both (D6). `cargo artic check` runs the compiler checks against the source-based type index, so it needs no build (D22, M10-18).

## 6. Reactivity: signals, properties, bindings, MVVM

Signals are the only change-propagation mechanism; `Property<T>`, bindings, styles, and view-models are built on them, so there is one invalidation path. A node's dirty flags hear its properties through the same signals: each property the tree lists has a sink, a mark its signal calls synchronously in the write that reaches it, which marks the node. Bindings are typed end to end: `x:DataType` is required wherever `{Binding}` appears, and there is no string-path reflection in any build (D1).

### `x:DataType` scope (D2)

- `x:DataType` on the root or on a `DataTemplate` applies to every descendant until another `x:DataType` or `DataTemplate` starts a new scope.
- A `DataTemplate` used as an `ItemTemplate` infers its item type from the bound `ObservableVec<T>`, so item templates rarely need the attribute.
- When no type can be found, the compiler, the loader and the language server report the same diagnostic: the file, line and column, and the attribute to add.

### Signal core (`artic-core::reactive`)

- `Signal<T>`: reactive cell; `get()` records a dependency when read inside an effect, `set()` marks dependents dirty. `Copy` handle into a runtime-owned tree; `!Send`, UI-thread only.
- `Memo<T>`: derived signal, recomputed lazily when a dependency changes and its value is read.
- `effect`: a function that registers a closure re-run when its dependencies change. `set()` never runs effects directly; it marks dependents dirty and queues effects. Queued effects run in topological order (glitch-free) at a flush point: the end of the current dispatcher task, the end of the outermost `batch`, or an explicit `flush_effects()`. Memos are pull-based, so a read always sees current values.
- `batch(|| …)` makes its closure one flush point: several `set`s inside it produce one flush when the outermost `batch` returns. Inside a dispatcher task every task is already a flush point (D26).
- Ownership: signals and effects belong to a `Scope`; disposing a scope (a view subtree) disposes everything created in it. A node's properties and routed event handlers are disposed with their scope or their node, whichever goes first. Its attached values live until `UiTree::free` frees the node or the tree is dropped. Memos and effects a control creates still need the per-view scope. No leaks when a view is unloaded, no manual unsubscribe.
- `set()` always marks dependents dirty; `set_if_changed()`, for `T: PartialEq`, skips propagation when the value is unchanged.

### `Property<T>`

A `Property<T>` is a signal plus a value-precedence stack, so several sources can write the same property without fighting:

| Precedence (high → low) | Source |
| --- | --- |
| 1 | Animation |
| 2 | Local value (`Width="100"` in XAML, `.set()` in code) |
| 3 | Binding |
| 4 | Style setter (most specific matching selector wins, §8) |
| 5 | Type value: one a type gives its own instances over what they inherit, such as `Bold`'s weight |
| 6 | Inherited value (`inherits` properties only; an `inherits = f` property instead combines it with its own highest level, or its default) |
| 7 | Default |

The stack lives in one signal, and each write decides whether readers can see it: only a change of the effective value or of the level supplying it marks readers dirty, so a write below the winning level wakes nobody. `affects` metadata marks the node layout- or render-dirty when the effective value changes, through the property's sink. A property that inherits is linked to its source's signal while the source supplies its effective value, so a change on an ancestor passes down the linked signals to every node it reaches. Each property kind has a `static PropertyKey<T>` (name, `affects`, `Inheritance`: none, replace or combine) shared by every node type that has it. For `inherits` properties the Inherited level holds a link to the same kind of property on the nearest inheritance ancestor (the logical parent, or for a template instance's root the control it was built for) rather than a copy, so inherited values are never stale; the tree re-points the link when a node moves in the logical tree, and when a template root's bridge to its control forms or ends.

### Bindings

`{Binding Path, Mode, Converter, FallbackValue, ElementName, Source, RelativeSource}` — Avalonia's surface minus `StringFormat`. Every binding compiles to a typed closure over the declared `x:DataType`:

```rust,ignore
// generated for Text="{Binding Email, Mode=TwoWay}" with x:DataType="LoginVm"
bind_two_way(&mut tree, tb, |vm: &LoginVm| vm.email, |tb| &tb.text);
```

| Mode | Behavior |
| --- | --- |
| `OneWay` (default) | effect: source signal → property |
| `TwoWay` | plus property → source on local change; default for `TextBox.Text`, `CheckBox.IsChecked`, `Slider.Value`, `ComboBox.SelectedItem` |
| `OneTime` | read once at bind |
| `OneWayToSource` | property → source only |

- Source: `DataContext` (typed as the `x:DataType`) by default; `ElementName` resolves an `x:Name` in the same scope to its concrete control type; `RelativeSource={RelativeSource TemplatedParent}` inside templates; `Source={StaticResource}` for resources.
- Wrong path, wrong type, or a `Mode=TwoWay` on a read-only field is a compile error in the compiled path.
- Converters are plain generic types: `trait Convert<From, To> { fn convert(&self, v: &From) -> To; fn convert_back(&self, v: &To) -> Option<From>; }`; referenced via `{StaticResource}` or `{x:Static}`. No `dyn Any`.
- Path grammar: `A.B.C`, indexers `Items[0]`, `.` for the context itself. No method calls.
- `DataContext` is `Property<Option<NodeId>>` pointing at a view-model node in the tree, typed through `x:DataType`; downcast happens once at bind time, never per read.

### Hot-reload bindings

Planned (M2): the runtime loader (§5) doesn't bind yet.

The runtime loader cannot compile a closure, so `#[derive(ViewModel)]` also emits a static accessor table for the type: `path name → typed accessor` (an enum over the field's signal handle kinds). The loader looks up the path in the table for the `x:DataType` in scope; a missing path is a load error shown in the overlay. Same semantics as the compiled binding, no reflection, no `Box<dyn Any>`. Tables for every view-model are linked with the `xaml-hot-reload` feature. With `xaml-runtime`, only view-models marked `#[view_model(expose)]` get a table, covering their `pub` members. The runtime loader reports an unexposed view-model the same way it reports a missing binding path. Hot reload and the compiler can name the exposure attribute to add when checking trusted views (D23).

### MVVM layer

```rust,ignore
#[derive(ViewModel, Default)]
pub struct LoginVm {
    email: Signal<String>,
    password: Signal<String>,
    #[memo(email, password)] can_submit: Memo<bool>,
}
impl LoginVm {
    fn can_submit(&self) -> bool { !self.email.get().is_empty() }
    #[command(enabled = can_submit)]
    async fn sign_in(&self, cx: &VmCx) -> Result<(), AuthError> { /* … */ }
}
```

- View-models are ordinary structs whose fields are `Signal<T>`/`Memo<T>`; no `#[observable]` wrapper, no `INotifyPropertyChanged` analogue. The derive only registers the type, generates the hot-reload table, and wires `#[memo]` and `#[command]`.
- `#[command]` turns a method (sync or `async`) into a `Command` value the view can bind: `execute()` spawns it on the UI executor; `enabled: Memo<bool>`; `running: Signal<bool>` while an async command is in flight. Parameters are typed: `fn delete(&self, id: ItemId)` binds with `CommandParameter="{Binding Id}"` and the compiler checks the type.
- Errors returned from a command surface as a `Signal<Option<E>>` on the command for the view to bind; nothing is thrown.
- `ObservableVec<T>`: signal-backed list emitting `Inserted/Removed/Moved/Reset` diffs so `ItemsControl` updates rows without rebuilding.
- View-models are UI-thread objects; background work returns results via `Dispatcher::post` (§11). `VmCx` gives access to the dispatcher and to services registered on the `App`.

### Open question

- [x] Should signals be the *public* API for app code too (Leptos style `let count = signal(0)` in a Rust-only view)? Decided: yes; it is the same API the view-model fields use (D6).

## 7. Visual tree, layout, and controls

Two trees, as in WPF/Avalonia: the **logical tree** (what the view declared; scope for `DataContext`, resources, names) and the **visual tree** (what is measured and drawn, including template expansions). Both live in the same tree; each node stores its logical parent and visual parent separately. The root of a template instance has no logical parent; inherited values reach it from its control (`UiTree::inheritance_parent`). The logical and visual links together never form a cycle.

### Element traits and composition

There is no control class hierarchy. A control is a struct that embeds the state it needs and implements the traits for the behavior it has; `#[element]` gives it the four property groups every control has and delegates the shared parts to them.

```rust,ignore
pub trait Element: Object + Layoutable {          // Layoutable (§7 Layout protocol) brings measure/arrange
    fn render(&self, cx: &mut RenderCx, scene: &mut SceneBuilder);
    fn is_hit_test_visible(&self) -> bool { true }
    fn hit_test(&self, cx: &HitTestCx, point: Point) -> HitTestResult { cx.bounds_test(point) }
    fn on_event(&mut self, cx: &mut EventCx<'_>, event: &InputEvent<'_>) -> Handled { Handled::No }
    fn accessibility(&self, cx: &AccessCx) -> accesskit::Node;
    fn layers(&self, size: Size) -> Layers { Layers::default() }   // transform and opacity around the node and its children, visibility, z-index
    fn clip(&self, size: Size) -> Option<Shape> { None }           // clip around the children
    fn on_apply_template(&mut self, cx: &mut TemplateCx<'_>) {}
    fn state_dyn_mut(&mut self, state: TypeId) -> Option<&mut dyn Any> { None }
}
pub trait ElementImpl {                           // what a control writes; #[element] calls it
    fn measure_override(&self, cx: &mut MeasureCx, available: Size) -> Size { cx.measure_children(available) }   // by default the children share one box
    fn arrange_override(&self, cx: &mut ArrangeCx, size: Size) { cx.arrange_children(Rect::new(0.0, 0.0, size.width, size.height)) }
    fn render(&self, cx: &mut RenderCx, scene: &mut SceneBuilder) {}
    fn on_event(&mut self, cx: &mut EventCx<'_>, event: &InputEvent<'_>) -> Handled { Handled::No }   // first at its node while the event is unhandled; not called while disabled
    fn accessibility(&self, cx: &AccessCx, node: &mut accesskit::Node) {}   // adds to the default node
    fn clip(&self, size: Size) -> Option<Shape> { None }                   // clips the element's descendants, not its own drawing
    fn on_apply_template(&mut self, cx: &mut TemplateCx<'_>) {}
}
pub trait HasState<S> { fn state(&self) -> &S; fn state_mut(&mut self) -> &mut S; }
// State traits: only methods the state determines, defaulted, given by blanket impls
pub trait Templated: Element + HasState<TemplateState> { fn template(&self) -> &Property<Option<ControlTemplate>> { /* … */ } }
pub trait HasContent: Element + HasState<ContentState> { fn content(&self) -> &Property<Content> { /* … */ } }
pub trait Selecting: Element + HasState<SelectionState> { fn selection(&self) -> &Selection { /* … */ } }
impl<T: Element + HasState<ContentState>> HasContent for T {}   // and likewise for the others

#[element]                                        // adds the groups and derive(UiType), which writes Default
#[derive(Debug)]
pub struct Button {
    #[element(state)] #[ui(flatten)] pub content: ContentState,    // HasState<ContentState>, so HasContent
    #[element(state)] #[ui(flatten)] pub template: TemplateState,  // HasState<TemplateState>, so Templated
    #[ui] pub click: Event<ClickEvent>,
    #[ui] pub command: Property<Option<Command>>,
}
impl ElementImpl for Button { /* measure_override, render, on_event, … */ }
```

- Four property groups hold the universal state, each in a field `#[element]` adds: `layout` (`Width/Height/Min*/Max*`, `Margin`, `HorizontalAlignment/VerticalAlignment`), `appearance` (`Visibility`: `Visible`, `Hidden` keeps its space, `Collapsed` takes none, and there is no `IsVisible`, see [the elements design](../design/element.md#visibility); `Opacity`, `ZIndex`, `RenderTransform` as CSS transform functions: `translate(10, 0) rotate(45)`), `interaction` (`IsEnabled`, `IsHitTestVisible`, `Focusable`, `Cursor`, `ToolTip`, v1: text) and `identity` (`Name`, `Classes`). `DataContext` joins them with data binding. A control changes a group's default with `#[ui(override_defaults)]` and an `OverrideDefaults` impl that calls `Property::set_default`.
- Reusable state structs (`ContentState`, `TemplateState`, `SelectionState`, `RangeState`) replace the WPF base classes `ContentControl`, `TemplatedControl`, `SelectingItemsControl`, `RangeBase`. For each `#[element(state)]` field of type `S`, `#[element]` implements `HasState<S>` for the struct and exposes the field through `Element::state_dyn_mut`. A blanket implementation gives each such element the matching state trait. `TemplateState` and `Templated` live in `artic-element`. See [the elements design](../design/element.md).
- Style selectors match on the Rust type name; "derived type" matching (`Button` matching a `ToggleButton`) does not exist. A style meant for several controls lists them or uses a class.
- App-defined controls use the same `#[element]` on the same traits; nothing in the framework is special-cased.
- `Content` is an enum, not `Box<dyn Any>`: `Text(String)`, `Node(NodeId)`, `Data(DataRef)` (a view-model node plus a `DataTemplate` lookup).

### Layout protocol

WPF two-pass measure/arrange with these rules:

1. `measure(available)` returns the desired size, including `Margin`. The cache keeps the last
   result per node. Measure runs again when the available size changes or invalidation reaches
   the node. `LayoutManager::invalidate_measure`, an `Affects::LAYOUT` change or a visual child
   list edit invalidates it. An `Affects::PARENT_LAYOUT` change invalidates measure on the
   current visual parent.
2. `arrange(rect)` positions children. `Layout` applies alignment and `Margin` before the element's
   `arrange_override`, so control authors only place children. `LayoutManager::invalidate_arrange`
   schedules that node to arrange again. An `Affects::PARENT_ARRANGE` change on a child schedules
   its current visual parent instead. Neither request requires a new measure.
3. Infinite constraints are legal (`ScrollViewer`, `StackPanel` on its axis). An element that returns an infinite desired size is a bug and panics in debug.
4. Layout runs top-down from the highest dirty node. During the upward pass a dirty leaf whose
   desired size stays the same stops propagation. The manager handles `Affects::PARENT_LAYOUT`
   and `Affects::PARENT_ARRANGE` before that pass, so both requests reach the current visual
   parent even when the child's size stays the same.
5. Units are logical pixels (`f32`); the platform layer supplies the scale factor; rounding to device pixels happens in `arrange` (`PixelGrid::snap`), edge by edge so neighbors never leave a pixel's gap. Measure never sees the scale: `MeasureCx` has none, so a desired size can be known before a surface exists, and a scale change arranges again without measuring ([surface design](../design/surface.md)).
6. Layout is synchronous and single-threaded; a `LayoutManager` runs it once per frame after effects.

`measure` and `arrange` take `&self`: an element's inputs are its properties, and what layout works out (each node's last available size, desired size and rectangle) lives in the `LayoutManager`, so a parent measures its children through `MeasureCx` while the tree is only shared. `LayoutManager` finds a node's `Layoutable` through a `LayoutNodes` lookup the frame pipeline provides, so `artic-layout` never names `Element`. A node is measured again when it's marked `Affects::LAYOUT` (a layout property changed, or its visual children did) or offered a different size.

Before collecting nodes to measure, the manager drains `Affects::PARENT_LAYOUT` and marks each
current visual parent `Affects::LAYOUT`. It then drains `Affects::PARENT_ARRANGE` and schedules
each current visual parent with a layout record to arrange again. For example, a grid cell
change can affect track sizes, while a canvas offset only moves the child.

Rectangles are relative to the parent. In release builds, an invalid size or rectangle counts
as zero instead of panicking.

### Panels (v1)

| Panel | Semantics |
| --- | --- |
| `StackPanel` | `Orientation`, `Spacing` |
| [`DockPanel`](../design/panels.md#7-dockpanel) | Children dock in order to `Left` (default), `Top`, `Right` or `Bottom` through `DockPanel.Dock`. Each measures in the space left and takes a strip capped at that space. `LastChildFill` defaults to `true`, so the last child in layout fills the rest. With `false` it takes a strip too. |
| [`Grid`](../design/panels.md#6-grid) | `RowDefinitions` and `ColumnDefinitions` accept fixed lengths, `Auto` and weighted stars, as in `ColumnDefinitions="Auto,*,2*"`. Definition lists written as text or as elements accept up to 1,024 tracks per axis. Stars measure as Auto at infinity. Spans grow only Auto tracks. `Grid.Row` and `Grid.Column` start at zero. `Grid.RowSpan` and `Grid.ColumnSpan` start at one. All clamp to the final track. |
| [`WrapPanel`](../design/panels.md#9-wrappanel) | Children flow in rows by default or in columns with `Orientation="Vertical"`. `ItemWidth` and `ItemHeight` fix slot dimensions independently. An infinite extent along the flow keeps all children on one line. |
| [`Canvas`](../design/panels.md#8-canvas) | Measures children without constraints and asks for zero space. Children keep their natural size and may extend past the edges. `Canvas.Left` wins over `Canvas.Right` and `Canvas.Top` over `Canvas.Bottom`. Non-finite offsets count as unset. With neither edge set on an axis, the child starts at zero. Offset changes only require the parent to arrange again. |
| [`UniformGrid`](../design/panels.md#10-uniformgrid) | Equal cells fill by row. `Rows` and `Columns` must be positive when set. With both unset, round the square root of the child count up for the columns and use enough rows to fit. A child past the final cell gets no layout. |
| `Panel` | a property group with `Background`; each panel declares its own `Children` |

### Control set (v1)

| Control | Composed of | Template parts (`PART_*`) | Notes |
| --- | --- | --- | --- |
| `TextBlock` | groups | — | `Text`, `Inlines` (Run, Bold, Italic), `TextWrapping`, `TextTrimming`, `TextAlignment`, `MaxLines`, `LineHeight`; the font and `Foreground` are `TextElement`'s inherited attached properties (`TextElement.FontFamily`, `.FontSize`, `.FontWeight`, `.FontStyle`, `.Foreground`), which a `TextBlock` can also set as its own |
| `Image` | groups | — | `Source` (path/bytes), `Stretch` |
| `Border` | groups | — | child, padding, background, border brush/thickness, corner radius, `BoxShadow` |
| `ContentPresenter` | groups + content | — | resolves `Content` to text, node, or `DataTemplate` |
| `Button` | groups + content + template | `PART_ContentPresenter` | `Click`, `Command`, `CommandParameter`, `IsDefault`, `IsCancel` |
| `ToggleButton` | Button's parts + `ToggleState` | same | `IsChecked: Option<bool>` |
| `CheckBox`, `RadioButton` | as ToggleButton | same | `GroupName` on radio |
| `TextBox` | groups + template + `TextEditor` | `PART_TextPresenter`, `PART_ScrollViewer` | single/multi-line, selection, IME (§12), `Placeholder`, `PasswordChar`, `AcceptsReturn` |
| `Slider` | groups + template + `RangeState` | `PART_Track`, `PART_Thumb` | `Minimum/Maximum/Value`, keyboard steps |
| `ScrollViewer` | groups + content + template | `PART_Content`, `PART_HScrollBar`, `PART_VScrollBar` | smooth wheel scrolling, overlay scrollbars on macOS |
| `ItemsControl` | groups + template + `ItemsState` | `PART_ItemsPresenter` | `Items`, `ItemTemplate`, `ItemsPanel`; consumes `ObservableVec` diffs |
| `ListBox` | ItemsControl's parts + `SelectionState` | `PART_ScrollViewer` | `SelectedItem/Index`, `SelectionMode`, virtualization |
| `ComboBox` | as ListBox + `PopupState` | `PART_Popup`, `PART_Toggle` | popup rendered in the window's overlay layer |
| `TabControl` | ItemsControl's parts + `SelectionState` | `PART_TabStrip`, `PART_Content` | `TabItem` header/content |
| `Popup` | groups | — | overlay-layer primitive used by ComboBox, ToolTip |
| `UserControl` | groups + child | — | root for app views |
| `Application` | groups + surfaces | — | root of the tree; `Resources` and `Styles` (#122) |
| `Surface` | groups + child | — | a root the host presents: `Title`, `IsOpen`; platform settings are attached (`Desktop.Width`, `.Height`, `.SizeToContent`, `.Chrome`), see the [surface design](../design/surface.md) |

A `Templated` control can set a built-in `ControlTemplate` through `OverrideDefaults`. The theme dictionary (§8) will supply defaults in #117. The control looks up `PART_*` names in `on_apply_template` after the pass links the new root. A missing required part or a part of the wrong type causes a panic in debug builds. The lookup returns `None` in release builds.

### Virtualization

`ListBox` and `ItemsControl` with `VirtualizingStackPanel` realize only items intersecting the viewport plus a buffer, recycle containers, and support variable item heights with an estimated-size scroll extent. `ObservableVec` diffs map to container insert/remove without a full reset.

### Open questions

- [x] `Grid` short syntax only, or also the `<Grid.ColumnDefinitions>` element form? Decided: both (the element form is what the spec allows; the string form is the collection written as text, through `FromStr`) (D6).
- [x] Ship `SplitView`/`Expander` in v1 or defer? Decided: defer to v2 (D6).

## 8. Styling, resources, templates, themes

Styling is Avalonia's model: `Style` objects with a CSS-like `Selector` and a list of `Setter`s, collected in `Styles` on any element or in a theme; matching is indexed and incremental, so a pseudo-class change re-evaluates only styles whose selector mentions that class.

### Selector grammar (v1)

| Selector | Matches |
| --- | --- |
| `Button` | the exact Rust type; `ToggleButton` does not match `Button` (D3) |
| `Button.primary` | element whose `Classes` contains `primary` |
| `Button#submit` | `x:Name`/`Name` = `submit` |
| `Button:pointerover`, `:pressed`, `:focus`, `:focus-visible`, `:disabled`, `:checked`, `:selected` | pseudo-classes set by the control (`PseudoClasses::set`) |
| `Button:not(.primary)` | negation |
| `StackPanel > Button` | direct child (visual tree) |
| `StackPanel Button` | descendant |
| `Button /template/ ContentPresenter` | inside the control's template (template boundary is opaque otherwise) |
| `Button[IsDefault=True]` | property equals literal (type-converted) |
| `:nth-child(2n+1)`, `:nth-last-child` | index in parent's children |
| `Button, TextBlock` | list |
| `^` / `:is(Button)` | no; deferred |

Specificity: (id, class+pseudo+attr, type), CSS rules; later styles in the same collection win ties; styles closer to the element in the tree win over theme styles.

```xml
<Style Selector="Button.primary:pointerover">
  <Setter Property="Background" Value="{DynamicResource AccentHover}"/>
</Style>
```

### Setters

- `Setter` writes at precedence 4 (§6) through the property's typed setter (D9); removal (selector stops matching) reverts to the next value in the stack — no need to "unset".
- `Setter Property="Template"` sets a `ControlTemplate`; `Setter Property="Theme"` (v2) is out.
- Animations: `Transitions` (`<DoubleTransition Property="Opacity" Duration="0:0:0.15"/>`) animate a property between its old and new effective value; keyframe `Animation` is v2.

### Resources

- `ResourceDictionary` on any element (`Resources` property), on `Application`, and via `MergedDictionaries` (`Source="avares://…"`-style URIs replaced by `Source="crate://my_crate/themes/dark.xaml"` resolved at build time, or a file path with the runtime loader).
- `{StaticResource Key}`: resolved once at load, walking logical parents then application then theme; missing key is a compile error in the compiled path.
- `{DynamicResource Key}`: resolved through a signal; swapping a dictionary (theme change) updates every consumer.
- Resource values are any registry type; converters apply to string values by target property type.

### Templates

| Template | Sets | Special bindings |
| --- | --- | --- |
| `ControlTemplate` | `TemplatedControl.Template`; `TargetType` required | `{TemplateBinding Prop}` = one-way to templated parent; `{Binding RelativeSource={RelativeSource TemplatedParent}}` for two-way |
| `DataTemplate` | `ContentControl.ContentTemplate`, `ItemsControl.ItemTemplate`; `x:DataType` enables compiled bindings | `DataContext` = the item |
| `ItemsPanelTemplate` | `ItemsControl.ItemsPanel` | — |
| `DataTemplates` collection | on any element; selected by `x:DataType` against the item's registered type | implicit templates |

The [template pass](../design/templates.md) calls the factory for each control before layout. Each instance has its own name scope, so `x:Name` inside it cannot collide with the view's names. An instance owns exactly the nodes its factory created, and replacing or removing it frees only those. The templated parent of a node (`templated_parent`) is its owner: the control the instance was built for, for the nodes its factory created directly, and the owning node for a node of a nested scope. The `TemplatedParent` source in section 6 and the `/template/` selector boundary below rely on that relation (#85, #106), and #85 decides whether a binding to the templated parent resolves past an owning part. The XAML compiler and runtime loader will supply factories in a later change under #84.

### Themes

- `artic-theme` ships light and dark dictionaries plus the default `ControlTemplate` for every v1 control; the app picks with `<Application.Styles><ArticTheme Mode="System"/></Application.Styles>` (D18). The earlier plan for a Microsoft Fluent theme (`FluentTheme`, `artic-theme-fluent`) is dropped.
- The theme is token based. Scale tokens cover color (50 to 950 per hue), spacing, radius, shadow and type; semantic tokens (accent, surface, text, border) map onto the scales per light and dark mode. Controls reference semantic tokens only. v1 has no utility classes.
- `Mode="System"` follows the OS setting via the host's color-scheme capability and swaps dictionaries through `DynamicResource`.
- Mobile-specific sizing (44 px touch targets, larger fonts) is a second variant dictionary, `ArticTheme Density="Touch"`, selected automatically when the primary input is touch (§12) or forced.

### Open questions

- [x] Style inline in code-behind (`Style::new("Button.primary").setter(…)`) as a supported builder API in v1? Decided: yes; it is what the compiler emits anyway (D6).
- [x] Media-style queries (`:screen(compact)` pseudo-class from window width) for adaptive layouts across desktop and phone? Decided: yes, as pseudo-classes on the root set by the platform layer (D6, M5-14).
- [x] A CSS-syntax stylesheet format instead of, or next to, `<Style>`/`<Setter>` markup? Decided: next to it, in v2. The semantics stay as defined here (selectors, specificity, typed setters, precedence 4); only the syntax is new, and it compiles to the same builder calls as XAML styles. v1 keeps the public `Style`, `Selector` and `Setter` API free of XAML-specific types so the v2 parser can target it directly; the span and diagnostic types live in `artic-diagnostics`, below every UI language, so they serve both parsers ([architecture](../architecture.md)). The resource-reference syntax (`{DynamicResource}` equivalent) is decided with the v2 design (D28).

## 9. Events, routing, commands, code-behind

Input becomes routed events (tunnel then bubble through the visual tree, as in WPF), and app code receives them either as `x:Class` handler methods or as `Command` bindings; both are first-class and can coexist in one view.

### Routed events

- `RoutedEvent<A>` is a static descriptor with a name, an argument type `A` and one routing strategy. `raise` follows the visual tree from root to target (`Tunnel`, used by `Preview*` events), from target to root (`Bubble`) or visits the target alone (`Direct`). `raise_with_preview` runs a preview and its pair over one route, each with its own strategy. The second phase starts with the preview's handled state.
- The tree stores handlers per node, keyed by event. A handler returns `Handled::Yes` to skip later normal handlers, even on the same node. `subscribe_including_handled` registers a handler that also sees handled events. The route and subscriptions for both phases are fixed before the first handler runs. A handler added during a raise runs from the next raise. A handler whose node is freed or whose scope is disposed before its turn is skipped.
- Core events: `PointerPressed/Released/Moved/Entered/Exited/Wheel`, `Tapped`, `DoubleTapped`, `LongPressed` (touch long-press), `KeyDown/KeyUp`, `TextInput`, `GotFocus/LostFocus`, `Loaded/Unloaded`, `AttachedToVisualTree/Detached`, `SizeChanged`. `PointerPressed`, `PointerReleased`, `PointerMoved`, `PointerWheel`, `KeyDown`, `KeyUp` and `TextInput` each have a `Preview*` event that tunnels before them; `PointerEntered`, `PointerExited`, the lifecycle events and `SizeChanged` are direct, and `GotFocus` and `LostFocus` bubble; the `artic_element::events` rustdoc lists each with its strategy. The runner raises the lifecycle events itself, the structural ones as it settles and `Loaded` and `SizeChanged` in the frame, between layout and composition ([lifecycle events design](../design/lifecycle-events.md)).
- Class handling: on the main phase of an input event, `Element::on_event` runs at each node of the route before that node's handlers, only while the event is unhandled. Handling it skips the node's handlers and the rest of the route. A disabled element skips only its own `on_event`; its handlers still run. A control's own requests (raising an event, capture, focus) apply right after `on_event` returns, before the node's handlers ([input events design](../design/input-events.md) section 3).
- Gesture recognition (`Tapped`, `DoubleTapped`, `LongPressed`, pan/pinch via `GestureRecognizer` attached collection) runs on raw pointer events in the platform layer and raises the gesture event at the hit-test target, so mouse and touch produce the same high-level events.
- Hosts report raw input in web-standard vocabulary (W3C Pointer Events, UI Events `key`/`code`, the Standard Gamepad mapping), in physical pixels. artic maps keys and gamepad buttons to actions (`Next`/`Previous`, `Up`/`Down`/`Left`/`Right`, `Activate`, `Cancel`, `Menu`) and moves focus directionally from layout geometry, so a gamepad-driven device needs no adapter-side navigation ([backend design](../design/backends.md) §5).
- Control-level events (`Button.Click`, `SelectionChanged`, `TextChanged`, `Checked`) are ordinary routed events raised by the control.

### Code-behind (`x:Class`)

```rust,ignore
#[ui_class("login.xaml")]   // includes the compiled view, relative to this file
#[derive(Debug)]
pub struct LoginView {
    // generated: ui: login_view::View, holding email: Handle<TextBox> and every x:Name
    attempts: u32,               // user fields, each starting at its Default
}
impl LoginView {
    fn on_click(&mut self, cx: &mut ViewCx, args: &RoutedEventArgs) {
        self.attempts += 1;
        cx.get(self.ui.email).text.set(String::new());
    }
}
```

- The struct is the view's root element: `#[ui_class]` makes it an element with `UserControl`'s members, holds the view's named nodes in one `ui` field, and adds `create(&mut UiTree) -> Handle<Self>`, which builds the whole view with the struct at its root ([code type design](../design/ui-class.md)). Like any element, the struct derives `Debug` itself. With #82 it also generates a handler table `name → fn` used by both paths.
- Handler signature is `fn(&mut self, &mut ViewCx, &Args)`; `ViewCx` gives tree access and the dispatcher. Handlers are `&mut self`, so no interior mutability in code-behind.
- A handler name that does not exist is a compile error in the compiled path, a load error in the runtime path.
- Code-behind and view-model are both available: `self.view_model::<LoginVm>()` returns the `DataContext` downcast.

### Commands

- `Command` is a concrete value produced by `#[command]` on a view-model method (§6): `execute(&self, param: P)`, `enabled: Memo<bool>`, `running: Signal<bool>`. No trait object; the parameter type `P` is checked at compile time against `CommandParameter`.
- `Button`, `MenuItem` (v2), and `KeyBinding` consume commands; `IsEnabled` follows `enabled` unless a local value overrides it.
- `KeyBindings`: `<UserControl.KeyBindings><KeyBinding Gesture="Ctrl+S" Command="{Binding Save}"/></UserControl.KeyBindings>`; `Cmd` on macOS maps from `Ctrl` via `PlatformModifier`.
- Handlers return `Handled::Yes` or `Handled::No`. `Yes` skips later normal handlers on the route, even on the same element. Handlers registered with `subscribe_including_handled(…)` (`HandledEventsToo`) still run.

### Focus and keyboard navigation

- One focused element per window; `Focusable=true` opts in. `Tab`/`Shift+Tab` follow visual order with `TabIndex` overrides; arrow keys within `SelectingItemsControl`. `:focus-visible` is set only after keyboard navigation, so touch/mouse do not draw focus rings.
- On mobile, focusing a `TextBox` requests the soft keyboard through the host's `text_input` capability; `Surface` content scrolls to keep the focused element above the keyboard inset (§10).

### Open question

- [x] Async handlers (`async fn on_click`) allowed directly, spawned on the UI executor? Decided: yes, same as async commands; the handler takes an owned `ViewHandle` because it cannot hold `&mut self` across an await (D6).

## 10. Rendering, windowing, platform layer

Backends are adapters. A **`Host`** drives the screen (surfaces, input, the event loop) and a **`Renderer`** turns the `Scene` into pixels; an adapter crate implements one or both, and anyone can add one without changing app or artic code. The [backend design](../design/backends.md) (#240) fixes the seams. v1 ships four adapters: `artic-winit` (the host on the five native targets), `artic-web` (the host in browsers), `artic-vello` (the renderer, on WebGPU in browsers) and `artic-vello-webgl` (the WebGL2 renderer, the web fallback). Launchers select the adapters for their targets.

On Windows, macOS and Linux, `artic-launch` chooses `artic-winit` and `artic-vello`. An app can use the attribute, call the launcher from its own `main`, or pass explicit adapters to `artic::run`. The annotated function returns `artic::App` or `Result<artic::App, E>` with `E: Into<artic::Report>`. Construction errors reach `main` before a window opens.

The snippets are alternative entry points for an application with a `my_app` library. They use `rust,ignore` because that library is application code.

```rust,ignore
#[artic_launch::main]
fn app() -> artic::App {
    my_app::app()
}
```

```rust,ignore
fn main() -> Result<(), artic::Report> {
    artic_launch::run(my_app::app())
}
```

```rust,ignore
fn main() -> Result<(), artic::Report> {
    artic::run(artic_winit::Host::new()?, artic_vello::Renderer::new()?, my_app::app())?;
    Ok(())
}
```

The browser needs an asynchronous start function because the GPU opens asynchronously. This sketch uses the planned web adapters.

```rust,ignore
#[wasm_bindgen(start)]
async fn start() -> Result<(), JsError> {
    let canvas = artic_web::canvas("app")?;
    match artic_vello::Renderer::new_async().await {
        Ok(gpu) => artic::run(artic_web::Host::new(canvas)?, gpu, my_app::app())?,
        Err(_) => {
            let gl = artic_vello_webgl::Renderer::new_async(&canvas).await?;
            artic::run(artic_web::Host::new(canvas)?, gl, my_app::app())?
        }
    }
    Ok(())
}
```

The start function returns wasm-bindgen's `JsError`, which converts from any `std::error::Error`, so `?` passes artic's and the adapters' errors to the browser's console, though with the outer message only. The launcher in #461 shows every cause, through `artic_core::error::Chain` as [CONTRIBUTING.md](../../CONTRIBUTING.md#errors) asks. The sketch drops the WebGPU error for brevity; #462's launcher keeps it, and when WebGL2 fails too it shows a message in the page, set as text rather than through an HTML sink, naming what each renderer lacked, rather than leaving a blank canvas and only the WebGL2 error in the console. The names and arguments are proposals; #460, #461 and #462 settle them.

### Renderer

- `Renderer` trait: `accepts(TargetKind)`, `render(&Scene, SurfaceView)` and an optional `surface_lost`. A `SurfaceView` is the host's id, its size in device pixels, its scale, and a `Target`: `Handles` (`raw-window-handle`: OS windows, DRM/GBM screens, canvases; lent as an `Arc` the renderer may keep until the surface is lost; the renderer presents), `Pixels` (a CPU buffer; the host presents) or `Custom` (a type one adapter's host and renderer agree on). A renderer that doesn't accept what the host offers is a startup error. Other renderers, such as skia or a CPU `tiny-skia`, are adapter crates, not features.
- Retained `Scene`: each element owns a `SceneFragment` (a backend-neutral recording that each backend translates, D24) with an id unique in the process, and recording it again makes a new fragment with a new id, so a renderer may cache unchanged fragments; `render()` is called only for render-dirty nodes and the root composes fragments with transforms, clips, and opacity groups. Siblings are drawn in `ZIndex` order (ties in tree order), and a node that isn't `Visible` is skipped together with its subtree ([elements design](../design/element.md#7-accessibility-and-composition)). Untouched subtrees cost nothing per frame.
- Primitives, all required of every renderer and all drawable on a CPU: paths (fill/stroke), rounded rects, images, glyph runs, linear/radial gradients, box shadows (blurred rect), clip (rect, rounded rect, path), layers with opacity and blend mode `Normal` only. Images are shared data (`Arc<ImageData>`) that a renderer uploads once and caches.
- Text: artic shapes and breaks lines with `parley` in `artic-text`, with system font discovery via `fontique`, so layout doesn't depend on the renderer. The scene carries positioned glyph runs; a renderer only draws glyphs (`skrifa` outlines for CPU renderers) and caches them as it needs to; vello caches outlines itself, keyed by font identity, so fonts keep a stable identity. Emoji: `COLRv1` via `vello` where supported, bitmap fallback.
- `wgpu` backends (the `artic-vello` adapter): DX12 on Windows, Metal on macOS and iOS, Vulkan on Linux and Android, WebGPU in browsers. Android requires Vulkan 1.1; GLES-only devices are not supported in v1 and the app reports the missing capability instead of starting (D6, M7-03). vello needs compute shaders, so it can't run on WebGL2: in a browser without usable WebGPU the launcher uses `artic-vello-webgl` (`vello_gpu` on WebGL2) on the same canvas, and the page reports what is missing when neither starts (D29).
- Frame pacing: render only when dirty or an animation is running. Frames are per surface, each paced by its host's frame callback (`CADisplayLink`, `Choreographer`, `DwmFlush`, Wayland frame callbacks), so displays with different refresh rates each run at their own rate.

### `Host` trait

```rust,ignore
pub trait Host {
    type Error: std::error::Error + Send + Sync + 'static;           // the host's own failure
    fn targets(&self) -> TargetKind;                                  // checked against the renderer before run
    fn run(self, app: impl AppHandler + 'static) -> Result<(), Self::Error>; // may return at once (browser)
}
pub trait AppHandler {                                                // artic's side, called by the host
    fn started(&mut self, cx: &mut dyn HostContext, waker: Waker);
    fn woken(&mut self, cx: &mut dyn HostContext);
    fn idle(&mut self, _cx: &mut dyn HostContext) -> Option<Duration> { None }
    fn surface_changed(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, info: SurfaceInfo);
    fn surface_lost(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, loss: SurfaceLoss);
    fn event(&mut self, cx: &mut dyn HostContext, event: HostEvent);
    fn frame(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, target: Target<'_>, time: Duration);
}
pub trait HostContext {                                               // handed to every call
    fn request_frame(&mut self, surface: SurfaceId);
    fn exit(&mut self);
    fn clock(&self) -> Clock;
    fn windows(&mut self) -> Option<&mut dyn Windows> { None }        // capabilities: None = not available
    // … displays, clipboard, text input, cursor, accessibility, color scheme, insets, dialogs, menus
}
```

- Every host reports `SurfaceInfo { size, scale, display, refresh_rate }` when a surface appears or changes, and reports when the surface is lost. It delivers raw events (§9, plus gamepads) as `HostEvent` variants. #73 covers pointer, wheel, key and text input. Each host drives frames per surface and supplies a monotonic clock (`HostContext::clock`). Every frame's time counts from that clock's origin. The host wakes the loop when another thread posts to the `Dispatcher`. After drawing requested frames it calls `idle` before sleeping. A deadline returned by `idle` uses the same clock. If the host calls the handler again before sleeping to report a window that `idle` opened or closed, it takes another turn at once because the wake time may have changed. The host calls `woken` when the deadline arrives.
- Everything else is a capability whose default is `None`; artic decides the fallback at each use (no `clipboard`: Copy does nothing; no `windows`: each open `Surface` takes one whole host surface, in tree order, and one with no host surface left stays unbound). A new capability is a new default method, so existing adapters keep compiling.
- Several displays: a windowed host reports one surface per window, moving between displays with its scale and refresh rate; a host without `windows` reports one full-screen surface per display. The app's `Surface`s are assigned to OS windows (on the primary display; choosing another is #267) or to display surfaces in tree order, so a multi-screen app runs unchanged on both.
- The [host design](../design/host.md) (#39) fixes these traits: artic acts on the host only through the context it's handed, the target is lent only in `frame`, and a `Waker` lets other threads wake the loop, after which artic drains the `Dispatcher`.
- `run` doesn't have to block: a host whose loop can't block, such as a web host, installs its callbacks and returns, and app code can't tell the difference (D24).

Implementation of `artic-winit`: `winit` provides windows, input, DPI and lifecycle on all five targets, plus per-OS crates (`muda`, `rfd`, `arboard`, `accesskit_winit`, `jni`/`ndk` on Android, `objc2` on iOS/macOS).

Implementation of `artic-web`: `web-sys` and `wasm-bindgen` directly, not winit's web backend, because artic's input vocabulary is already the DOM's (§9), and the host needs the `requestAnimationFrame` timestamp, IME through a hidden text element, and focus inside the user's gesture (iOS raises the keyboard only then), which winit's runner can't guarantee (D29).

### Lifecycle events

| Event | Desktop | Mobile | Web |
| --- | --- | --- | --- |
| `Resumed` | after `Suspended` (the first start is `AppHandler::started`) | app foregrounded; GPU surface must be (re)created here | open (#461) |
| `Suspended` | — | backgrounded; surface destroyed, rendering stops, timers pause | open (#461) |
| `MemoryWarning` | — | drop glyph/image caches | — |
| `SafeAreaChanged`, `KeyboardInsetChanged` | — | root re-layout with new insets | keyboard inset from `visualViewport` (#464); no safe-area event |
| `ColorSchemeChanged` | yes | yes | yes (`prefers-color-scheme`) |
| `OrientationChanged` | — | yes (surfaces as `SizeChanged` + root pseudo-class) | — |
| `BackPressed` | — | Android; routed as a `Back` key event first, then `App::on_back` | browser Back (`popstate`), routed like Android's (#470) |

### Windows and popups

A `Surface` owns the visual overlay layer in which #134 positions popups above the window content.

- Desktop: each open `Surface` is a top-level window, with its own focus and render surface; popups (`ComboBox`, tooltips) are an overlay layer inside the owning window, not OS windows, so they render identically on all targets.
- Mobile: one host surface, sized to the screen. The first open `Surface` fills it, its content inset by the safe area by default (`RespectSafeArea="True"`); on a host with the `Presenter` capability (added with the mobile hosts), a second is presented over it as a sheet and `Mobile.Presentation` chooses another presentation; without it, a second `Surface` stays unbound.
- Web: one host surface, the canvas the page provides. The first open `Surface` takes it and a second stays unbound; several canvases on one page, each a surface, are v2 (#461). Whether the page's CSS or the `Surface`'s size sets the canvas's size is open (#461).
- Window chrome: `Desktop.Chrome`, `System` (OS decorations) by default or `None`. An `Extended` value (content under the title bar, OS buttons kept) is #173, for Windows and macOS; Linux follows in v2.

### Packaging

- Desktop: plain executables; `cargo bundle`-style packaging is out of scope for v1 (documented, not automated).
- iOS: static lib linked into an Xcode-generated app shell; `cargo artic ios` writes the shell project and `Info.plist`.
- Android: `cargo-ndk` + a Gradle shell project with a `NativeActivity` (via `android-activity` crate); `cargo artic android` writes the shell.
- Web: `cargo artic web build` writes a static folder (`index.html`, the JavaScript glue, the optimized `.wasm`, assets) that any static host serves; `cargo artic web serve` serves it locally with rebuilds and view hot reload. No cross-origin isolation headers are needed, since v1 uses no wasm threads (§11). The dev server listens only on loopback or on a LAN address the developer names, answers only requests addressed to it and reload connections from pages it served, and serves only the build's output; its reload clients stay out of release builds: the hot-reload client under the same `debug_assertions` gate as native hot reload (#458), the page-reload client because only the pages `serve` sends carry it. #474 and #472 hold the exact checks.

### Open questions

- [x] Rely on `winit` for iOS/Android in v1, or own the platform glue there (winit's mobile support has gaps around IME and safe areas)? Decided: winit with patches, own glue only for IME (D6).
- [x] Support GLES-only Android devices at all in v1 (needs the `skia` backend or a `vello` CPU fallback)? Decided: no. Require Vulkan 1.1 and document the gap (D6).
- [ ] Web lifecycle: does a hidden tab report `Suspended`, as a backgrounded mobile app does, though its canvas keeps the GPU surface? Open in #461.
- [ ] Web canvas size: does the page's CSS or the `Surface`'s size set it? Open in #461.
- [ ] Web renderer fallback: does WebGL2 also take over when WebGPU exists but vello's pipelines fail? Open in #462.

## 11. Threading and async

The UI is single-threaded by construction: the tree, signals, and view-models are `!Send`, and the only way in from another thread is `Dispatcher::post`. Async is runtime-agnostic: the framework ships a small single-threaded executor for UI futures and spawns no threads of its own in v1.

### Threads

| Thread | Owns | Notes |
| --- | --- | --- |
| UI thread (main) | event loop, tree, signals, layout, scene building, `accesskit` | must be the OS main thread on macOS/iOS/Android |
| Render thread (post-v1) | `wgpu` device/queue, surface present | v1 renders on the UI thread after layout (D6). The `Scene` is still handed over through a channel boundary so a render thread can be enabled later without an API change |
| App threads | whatever the app runs (tokio, rayon, std) | talk back only via `Dispatcher` |

- On the web there is one thread. The UI thread is the browser's main thread and never waits on anything: `Dispatcher` timers fire from `setTimeout` and futures are polled from the host's callbacks. With no thread to hand it to, the default `BlockingSpawner` queues each `spawn_blocking` job and runs it to completion on the main thread between frames, so the `Task` still resolves but a long job freezes the page while it runs; `spawn_blocking`'s documentation says so (#467). Wasm threads need cross-origin isolation and a nightly toolchain, so v1 doesn't use them; an app may plug in its own Web Worker spawner through `with_blocking`, a pattern #467 documents (D29).

### Dispatcher

- `Dispatcher::post_local(f: impl FnOnce())` queues a task on the current thread, the UI thread. `Dispatcher::post(f: impl FnOnce() + Send + 'static)` takes a task from any thread for the thread that installed the wake hook with `Dispatcher::set_wake`, which the runner's `WakeClaim` holds, and calls the hook, which wakes the event loop through the host's `Waker` the runner hands the claim when the loop starts; the next drain runs it. `set_wake` returns a `WakeHook` that removes the hook when it drops and can't be sent to another thread; the runner holds it, through the claim, until it drops, and tasks posted while no hook is installed wait for the next thread that installs one. The process has one hook at a time: while one is installed, `set_wake` from any thread returns `WakeTaken`, naming the thread that holds it, and leaves that hook in place. So `artic::run` claims the hook (`WakeClaim::take`) before the app's build closure runs, and `artic_platform::run` claims it for a runner that holds none before the host starts: an app run anywhere in the process while another runner lives returns `Error::WakeTaken` without building or starting its host. A runner a host starts without `run` that finds the hook taken reports the error to its `on_error` hooks and asks its host to exit.
- `Dispatcher::post_local_with(priority, f)` queues local work by priority. Each turn of `run_pending` takes the oldest task at the highest available priority, in order of `Input`, `Render`, then `Normal`. Both `post_local` and `post` use `Normal`. The dispatcher flushes effects after each task.
- `Background` waits for idle. `Dispatcher::run_idle()` runs foreground work and at most one background job. The runner settles and checks `Dispatcher::has_background_work()` before sleeping, so even work added during that settle gets another turn.
- `Dispatcher::spawn(future)` queues a first poll at normal priority and returns a local `Task<T>`. The future can hold UI state across an await. Await the handle for its value, drop it to cancel, or call `detach()` to let it finish without waiting. A panic during a poll propagates to the caller draining the queue and leaves the handle pending.
- Wakes coalesce until the queued poll runs. A wake from a different thread goes through `post`. Only the owning thread can poll the task. If another thread receives the post it discards the wake. With no wake hook the post waits, and further wakes coalesce until a hook owner runs it.
- The planned `Dispatcher::spawn_blocking(f) -> Task<T>` (#80) will use a caller-supplied `BlockingPool` through `BlockingSpawner`. The proposed defaults are a small thread pool on native targets and main-thread jobs on the web (see Threads).

### Runtime-agnostic contract

- Framework futures use only `std::future` + `Waker`; no `tokio::` types in public APIs.
- Apps can already run work with `tokio::task::spawn` and post the result to the UI thread. The planned blocking pool integration (#80) would also support `App::new().with_blocking(TokioSpawner(handle))`.
- `Dispatcher::timer(delay)` returns a `Timer` future. The deadline starts when the caller creates the timer. A zero delay is ready immediately. If the deadline exceeds `Duration::MAX`, the timer stays pending forever. Other timers register on the first poll and unregister on drop. The dispatcher wakes due timers when the foreground queues empty.
- `started` sets the host clock before the first drain. Calling `timer` without a clock panics at the caller. A future spawned while building the app can create a timer on its first poll. The clock stays until the next `set_clock`, which also changes the time source for outstanding deadlines.
- On the desktop, the host uses `ControlFlow::WaitUntil` for deadlines it can represent and `ControlFlow::Wait` otherwise. Timers need no thread of their own.

### Rules for app code

1. Touch the tree only from the UI thread; the tree's `NodeId` is `Send` but `UiTree` methods require `&mut UiTree`, which the runner lends only there: to views (`ViewCx`) and to its hooks. A task posted from another thread carries only `Send` data, so it records what changed and a hook applies it to the tree, as hot reload's after-drain hook loads the files its posted tasks mark due.
2. Signals are `!Send`; to publish from a worker, send the value and let the posted closure call `set()`.
3. A long computation in an effect or handler blocks input; the debug build warns on any dispatcher task over 16 ms.

### Open question

- [x] Render thread in v1, or render on the UI thread after layout (simpler; costs about 1 to 3 ms per frame of UI-thread time)? Decided: UI-thread rendering for v1 with the channel boundary already in the design so a render thread can be enabled later without API change (D6).

For the [stress workload](../../CONTRIBUTING.md#load-measurements), the reference laptop's
warm medians were 3.393 ms for layout, 1.358 ms for recording and 4.831 ms for rendering.
The three medians sum to 9.582 ms. The median of the combined work per frame can differ.
Divide each stage's [p50 budget](../../crates/artic-examples/stress-budgets.json), set on
2026-12-18, by 1.5 to recover its warm median.

## 12. Accessibility, text, and input

Accessibility, text editing, and input are cross-cutting: every control implements them through shared services rather than its own code, so a new control gets screen-reader support and IME for free by filling in a few traits.

### Accessibility

- `accesskit` on all six targets (Windows UIA, macOS/iOS NSAccessibility/UIAccessibility, Linux AT-SPI, Android via `accesskit_android`, and browsers through artic's DOM adapter, which mirrors the tree into hidden ARIA elements over the canvas; accesskit has no web adapter of its own yet). App strings reach the DOM only as text, never through an HTML sink (#466, #464). Each visible element's `accessibility()` returns a node with role, name, value, state, bounds, and actions; an element that isn't `Visible` gets no node (only the window's root keeps one, with no children), and neither do its descendants, whose nodes are rebuilt when it becomes `Visible` again; the tree is rebuilt incrementally from the nodes the compositor records again (render-dirty, resized, or given a new layout result), nodes whose arranged rectangle changed and nodes whose visible children changed, each placed by a transform in its parent's coordinates, and pushed at most once per frame, only when the tree changed or a screen reader asked for the whole tree, while a screen reader reads the window.
- Attached properties: `Accessibility.Name`, `.HelpText`, `.LabeledBy`, `.LiveRegion`, `.Role` override (D20, renamed from the WPF `AutomationProperties`).
- Actions (`Click`, `Focus`, `SetValue`, `ScrollIntoView`) arrive through the host's `accessibility` capability and are routed to the element like input.
- Reduced-motion and high-contrast OS settings surface as root pseudo-classes (`:reduced-motion`, `:high-contrast`) so themes react through selectors.

### Text

- Fonts: `FontFamily` accepts a list (`"Inter, Segoe UI, sans-serif"`); resolution through `fontique`, falling back to the engine's default family (`system-ui`, which `fontique` maps per platform); app fonts bundled via `Source="crate://…"`. In a browser artic can't read the system's fonts: `fontique` has no system backend on `wasm32-unknown-unknown`, and the Local Font Access API is Chromium-only behind a permission prompt (#469). So the web host ships one default Latin UI font under the SIL Open Font License, the app adds its own, and fallback fonts for other scripts and emoji are fetched from the app's own origin (never a third-party CDN) when a glyph is missing.
- `TextBlock`: shaping, bidi, line breaking (UAX #14), `TextWrapping`, `TextTrimming`, `TextAlignment`, `MaxLines`, `LineHeight`, inline runs with per-run brush/weight/style. The font and `Foreground` inherit down the logical tree through `TextElement`'s attached properties.
- `TextBox` editing model: `TextEditor` service (in `artic-core::text`) owns a `String` buffer, selection, undo/redo and word/line navigation. `TextBox` is a thin control over it. Grapheme-cluster cursor movement, `Ctrl/Alt+Arrow` word jumps, platform shortcut mapping (`Cmd` on Apple).
- IME: composition events (`ImeStart/Update/Commit`) from the platform draw the preedit inline with underline styling; the control reports the cursor rect through `set_ime` so candidate windows and the mobile keyboard position correctly. `InputMode` (`Text`, `Numeric`, `Decimal`, `Tel`, `Email`, `Url`, `Search`, as HTML `inputmode`) maps to keyboard types on mobile. On the web the host owns the IME glue: a hidden text element at the caret receives composition events and raises the soft keyboard (D29), and takes app strings only as text, as the accessibility bullet says.
- Clipboard: plain text in v1; rich text v2. Reading is async so the web host can implement it (D24, D29); keyboard paste on the web comes from the browser's `paste` event, which needs no permission prompt.

### Input

| Source | Normalized to |
| --- | --- |
| Mouse | `Pointer{ kind: Mouse, buttons, position }` |
| Touch (multi-point) | one `Pointer{ kind: Touch, id }` per contact; gesture recognizers combine contacts |
| Pen | `Pointer{ kind: Pen, pressure, tilt }` |
| Trackpad/wheel | `PointerWheel{ delta, position, modifiers }` with `delta` in lines or physical pixels |
| Keyboard | `Key{ logical, physical, state, repeat, modifiers }`, `TextInput{ text }` |

- Hit testing walks the visual tree in reverse paint order, honoring `IsHitTestVisible`, clips, transforms and `ZIndex`. `HitCache` reuses the last answer for the same root and point while `UiTree::structure_generation`, `UiTree::dirty_generation` and `LayoutManager::arrange_generation` match.
- Hover is tracked per pointer id as the chain of elements from the surface root to the one under the pointer. When the chain changes, `PointerExited` is raised on each element that left it, deepest first, then `PointerEntered` on each that joined it, outermost first, so an element is entered when the pointer is over it or any of its descendants, as `:pointerover` expects. A touch contact stops hovering when it is lifted, after its release is raised, and any pointer when it leaves the surface or is canceled ([input events design](../design/input-events.md) section 4).
- Pointer capture (`cx.capture_pointer()`) routes subsequent events to the capturing element until release; required for `Slider` and `ScrollViewer` drags.
- Touch targets: when the input mode artic tracks (the most recently used input) is touch, `TouchInflate` (default 8 px) expands hit rects of `Focusable` elements; the touch theme variant (§8) raises minimum sizes.
- Scrolling: `ScrollViewer` handles wheel, precise trackpad deltas, touch pan with inertia and overscroll bounce (iOS style, off by default on desktop), and keyboard.
- Keyboard shortcuts: `KeyGesture` parses from text such as `"Ctrl+Shift+S"` (`FromStr`); `Cmd` is written `Ctrl` and mapped per platform unless the gesture uses the explicit `Meta` modifier.

### Localization

- `x:Uid` reserved for it; v1 offers a `Localize` value provider (`{Localize Key}` in XAML) backed by a `Localizer` trait and RTL flow (`FlowDirection`) that mirrors layout in panels and `Margin`. The fluent-rs implementation (`.ftl` files) ships in the optional `artic-i18n` crate (D6).

### Open question

- [x] Ship the fluent-rs localizer in v1, or only the trait and the value provider? Decided: trait + value provider in core, the fluent-rs implementation as the optional `artic-i18n` crate (D6).

## 13. Tooling, testing, milestones, open questions

Build order follows the dependency graph in §2: nothing above a layer starts until that layer's tests pass, and the two XAML paths are diffed against each other from the first control onward.

### Developer tooling

- `cargo artic` subcommand: `check` (XAML diagnostics from the source-based index, no build), `new` (app template with a view, a view-model, and the theme), `ios`/`android` (shell projects), `web` (build, optimize and serve the web launcher, with view hot reload), `schema` (XSD from the registry), `lsp` (starts the language server), `inspect` (attach to a running debug app over a local socket to browse the visual tree, effective property values, and matched styles).
- Editor support: `artic-lsp` ships in v1 with an official VS Code extension and documented setup for Neovim, Helix and Zed (D21). It indexes controls and view-models from Rust source with `syn`, sharing the analysis code of the derive macros, so a new control is usable in the editor as soon as it is saved, without a build (D22). It provides diagnostics, completion (including binding paths), hover, go-to-definition, formatting and rename. An XSD generated from the registry (`cargo artic schema`) covers other XML-aware editors.
- Debug overlay (`F12` / three-finger tap): layout bounds, dirty-region flashes, frame time, hot-reload diagnostics.

### Testing

| Layer | Method |
| --- | --- |
| Parser | fixture corpus of `.xaml` → infoset snapshots (`insta`), including MS-XAML whitespace and markup-extension edge cases |
| Compiler vs runtime | compare serialized trees for resolving fixtures and rendered diagnostics for failing fixtures. Fixture app views cover code types. Fixtures naming a code type that no linked crate declares are listed as skipped. |
| Signals | property-based tests (`proptest`) for glitch-freedom and disposal; leak checks via tree counts |
| Layout | headless `UiTree` with no renderer: measure/arrange assertions per panel; fuzzed constraints |
| Rendering | golden-image tests via `vello` to an offscreen `wgpu` texture; tolerance-based compare, per-platform goldens only where fonts differ; `artic-vello-webgl` runs the same scenes in a browser, with its own golden only where its output differs (#462) |
| Controls | headless input simulation (`TestHost` implements `Host`, with a test renderer drawing to `Pixels`): click, type, tab, touch gestures; asserts on tree state and `accesskit` tree |
| Platforms | CI matrix: Windows, macOS, Ubuntu (X11 + Wayland via `weston` headless), iOS simulator, Android emulator (API 26 and latest), headless Chrome and Firefox (web tests, browser goldens, a size budget for the hello example) |

### Milestones

The milestones form three stages: the MVP, a desktop app built and styled in XAML and Rust; Feature complete; and 1.0, which also freezes the public API. Each milestone has one tracking issue, labeled `kind/tracking`, with the milestone's issues as its sub-issues. Its `release/mvp`, `release/feature-complete` or `release/1.0` label names the milestone's stage. The roadmap on artic.rs keeps its own stage list. Moving a milestone to another stage changes its tracker's label, the table below and that list. Milestones carry no dates and no version numbers (D16, amended by D30 and D31): the release workflow decides each version, 0.x until the public API freezes at 1.0.

| # | Milestone | Stage | Exit criteria |
| --- | --- | --- | --- |
| M0 | Foundations | MVP | Workspace, CI and repo policy; `artic-core` signals, tree, `Property<T>` and trees; registry derive verified on iOS, Android and with LTO; parser with full fixture corpus; builder API, loader value and value object designs |
| M1 | First pixels | MVP | `winit` + `vello` window on the three desktops; `Border`, `TextBlock`, `StackPanel`; compiled XAML; layout protocol, golden images, desktop `accesskit` adapter |
| M2 | Both paths | MVP | runtime loader, tree-diff test green, hot reload on desktop, `xaml-runtime` with hardened input, remaining panels and `Image` |
| M3 | Interaction | MVP | routed events, focus, dispatcher and async, code-behind, `ControlTemplate`, `ContentControl`, `Button`, `TextBox` with desktop IME, `ScrollViewer`; minimal MVVM: typed bindings, `ViewModel` derive, commands, key bindings, app services, exposed view-models (D4, D5) |
| M4 | Styling | MVP | selectors, setters, pseudo-class state, resources (`StaticResource`, `DynamicResource`, merged dictionaries), `Application` object, builder styles, restyle on hot reload, `cargo artic new` with a basic app template that builds and runs with hot reload |
| M5 | Theme | Feature complete | `ArticTheme` token set with light and dark dictionaries following the OS scheme, control templates with golden images, `Transitions`, screen-size pseudo-classes, shadows, dashed strokes, pixel-snapped chrome |
| M6 | Data | Feature complete | full typed binding surface, converters, `ObservableVec`, `ItemsControl`/`ListBox` with virtualization, `ComboBox`, `TabControl`, `Slider`, toggle/check/radio, `ToolTip` |
| M7 | Mobile | Feature complete | iOS and Android shells, lifecycle, safe areas, soft keyboard with own IME glue, touch gestures, touch density theme, page-stack navigation, mobile CI |
| M8 | Web | 1.0 | `artic-web` host on a canvas, `artic-vello` on WebGPU with a WebGL2 fallback on `vello_gpu`, registries on wasm, input, IME and soft keyboard, clipboard, DOM accessibility adapter, async timers and work, web OS services, fonts and assets without a file system, browser back, runtime XAML and hot reload, `cargo artic web`, web CI (D29) |
| M9 | Accessibility and polish | Feature complete | `accesskit` on all targets, `Accessibility.*` attached properties, `cargo artic inspect` and `cargo artic schema`, debug overlay, localization and RTL, `skia` backend, desktop OS services, multi-window, docs, sample apps (todo, settings, master-detail) |
| M10 | Language server | Feature complete | `artic-lsp` with source-based index, diagnostics, completion, hover, navigation, formatting, rename; VS Code extension; `cargo artic check` |

### Risks

- `vello` is pre-1.0 and its text stack (`parley`) is moving; pin versions; a second renderer is the insurance, and the backend seams make it possible without changing artic. `artic-vello-webgl` on `vello_gpu` (M8) is the first; upstream now calls compute vello experimental and plans `vello_gpu` as its main GPU renderer, so the default may change after v1 without app changes.
- The web depends on browser WebGPU, which is missing from Firefox on Linux and Intel Macs and from Chrome on most Linux GPUs, and off by default in Firefox for Android (an `about:config` switch in Beta and Nightly) (gpuweb implementation status, October 2026), and vello's compute pipelines fail on some Android GPUs under Chrome ([linebender/vello#1957](https://github.com/linebender/vello/issues/1957)). The WebGL2 fallback covers the first; whether it also takes over when WebGPU exists but vello's pipelines fail is open in #462. Its frame time and startup are measured in M8. `vello_gpu` panics on mask layers, complex filters and some blend modes, which artic's primitives don't use.
- The type registry on wasm depends on `inventory`-style static constructors (#241); until #459 proves them under wasm-bindgen, no wasm app can find its element types.
- `winit` mobile gaps (IME, safe areas, Android lifecycle) may force platform-specific glue earlier than planned (§10 open question).
- The compile-time registry across crates depends on `linkme` distributed slices, which need care on iOS (no dynamic linking), Android `cdylib` builds and with LTO; verified by the M0-05 spike (D11).
- Two XAML paths double the surface for subtle divergence; the tree-diff test is the mitigation and must stay in CI.

### Consolidated open questions

The web's questions are still open in their M8 issues; every other open question is closed. Decision IDs refer to issue #1.

- [x] Registry carries docs for tooling (§3): yes, `registry-docs` feature (D6).
- [x] Debug builds interpreted by default: no. `cargo artic check`: yes, on the source index (§5, D6, D22).
- [x] Signals as public API: yes (§6, D6).
- [x] Grid definition syntaxes: both. `SplitView`/`Expander`: v2 (§7, D6).
- [x] Builder-style styles and screen-size pseudo-classes: both in v1 (§8, D6).
- [x] CSS-syntax stylesheets: v2, as a second front end over the same style model (§8, D28).
- [x] Async code-behind handlers: yes, with `ViewHandle` (§9, D6).
- [x] Mobile glue: winit with own IME glue. GLES-only Android: not supported (§10, D6).
- [x] Render thread in v1: no, UI-thread rendering with a channel boundary (§11, D6).
- [x] fluent-rs localizer in v1: optional `artic-i18n` crate (§12, D6).
- [x] Mobile navigation: a minimal page stack with push/pop, Android back and iOS swipe-back; no tab bar or drawer (D7, M7-14).
- [ ] Web lifecycle events, canvas sizing and the WebGL2 fallback's scope (§10): open in #461 and #462.
- [x] Rust-only view API shape for v2: builder (`Button::new().content("Hi").on_click(…)`); the derive generates builder methods and the compiler emits builder calls in v1 (D8, M0-20).
- [x] `xaml-runtime` in release builds: kept, opt-in, bindings limited to `#[view_model(expose)]` view-models (D23).
- [x] Keeping a later web target possible without app changes: target-neutral app-facing APIs and a wasm32 check in CI (D24, M1-25). Superseded: the web is a v1 target, milestone M8 Web (D29).
- [x] Web host on winit's web backend or on `web-sys`: `web-sys`, as `artic-web` (D29).
- [x] Browsers without WebGPU: a WebGL2 renderer on `vello_gpu`, `artic-vello-webgl`, picked at run time (D29).
