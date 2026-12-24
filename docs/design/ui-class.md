# Design: code types with `#[ui_class]`

Issue: #52. Builds on: the [XAML compiler](xaml-compiler.md) (#49), the [builder API](builder-api.md) (#43), [UI languages beside XAML](dsl-neutral.md) (#305), `UserControl` (#48). Unblocks: #55 hello world, #82 event handlers, #180 the language server's type index.

A view's code type is the Rust type that holds its handlers and its named nodes ([dsl.md §9](../spec/dsl.md#9-language-features)); XAML names it with `x:Class`. `#[ui_class]` turns a struct into that type: the struct becomes the element at the root of its view, and holds the view's named nodes in one field.

## What an app writes

```rust,ignore
// src/views/login.rs
#[ui_class("login.xaml")]
#[derive(Debug)]
pub struct LoginView {
    attempts: u32,
}

impl LoginView {
    fn on_click(&mut self, cx: &mut ViewCx, _: &RoutedEventArgs) {
        self.attempts += 1;
        cx.get(self.ui.email).text.set(String::new());
    }
}
```

```xml
<!-- src/views/login.xaml -->
<UserControl xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup"
             x:Class="app::views::login::LoginView" Margin="16">
  <StackPanel Spacing="8">
    <TextBox x:Name="email" x:FieldModifier="pub(crate)"/>
    <Button Content="Sign in" Click="on_click"/>
  </StackPanel>
</UserControl>
```

```rust,ignore
let login: Handle<LoginView> = LoginView::create(&mut tree);
```

`RoutedEventArgs` exists since #76; `ViewCx` and the `Click="on_click"` wiring come with #82, and the sample shows where they go.

## The code type is the element

In XAML, `x:Class` on the root says the root *is* that class. Rust has no inheritance, so the code type takes the root's place instead of wrapping it: `LoginView` is an element with `UserControl`'s members, and the view's tree has one node where the spec's first sketch had two.

```text
LoginView { layout, appearance, interaction, identity, child, ui, attempts }
  └─ StackPanel
       ├─ TextBox "email"
       └─ Button
```

- `#[ui_class]` adds `#[element]` and the root's content fields, marked `#[ui(content)]`: `pub child: Child` for a `UserControl`, `pub surfaces: Children` for an `Application` ([facade design](facade.md#3-a-code-type-on-an-application)). Like any element, the struct derives `Debug` itself. So beside its own fields, the struct has every member its root has: for `LoginView`, the four groups and one child. The root's attributes (`Margin="16"`) set those members on `LoginView`.
- A handler (#82) gets `&mut LoginView` from the tree, typed, with no downcast and no second node.
- The root element of a view with a code type must be a type with `code_type_root`: a `UserControl` or an `Application` ([facade design](facade.md#3-a-code-type-on-an-application)). Another root, such as a `Surface` for a window, is a later issue: the code type would take that element's members instead.

The layout `UserControl` writes by hand today, "the children share my box and fill it", becomes `ElementImpl`'s default, as in Avalonia:

```rust,ignore
pub trait ElementImpl {
    /// The content's size within `available`. By default, the largest size the children want, as
    /// children sharing one box.
    fn measure_override(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size {
        cx.measure_children(available)
    }

    /// Places the children within `size`. By default, each child fills it.
    fn arrange_override(&self, cx: &mut ArrangeCx<'_>, size: Size) {
        cx.arrange_children(Rect::new(0.0, 0.0, size.width, size.height));
    }
    // …
}
```

`UserControl` then has an empty impl, `Surface` keeps only its `accessibility` override (the window role and title), and `#[ui_class]` writes `impl ElementImpl for LoginView {}`. A leaf with no children still measures as nothing, and `Border`, `StackPanel` and `TextBlock` override both methods already. `Application`, whose children are surfaces the host lays out on their own, is checked to make sure the default does nothing harmful there.

## The named nodes: one `ui` field

The compiled file already gathers every named node in a `View` struct of `Handle<T>`s. The code type holds that struct as one field, `ui`, instead of copying each handle onto itself:

```rust,ignore
pub struct LoginView {
    // added by #[ui_class]
    pub ui: login_view::View,
    // …
}
```

- `self.ui.email` is a `Handle<TextBox>`. `View` is `Copy`, so it can be passed around or destructured: `let login_view::View { email, .. } = self.ui;`.
- A named node can't collide with a field of the struct, so there is no collision error to report.
- The proc macro reads no file to learn the names: rustc resolves every field and type from the included code.
- For a view with a code type, `View` has no `root` field, since the code type is the root, and the root can't have an `x:Name`: `View` is built before the root is.

The compiled file is included in a module named after the struct in snake case (`login_view`), with the struct's visibility. The struct's `ui` field has the struct's visibility too, and each field of `View` has its node's field visibility (`x:FieldModifier`):

| Field visibility | `View` field | Reachable from |
| --- | --- | --- |
| none (the default) | `pub(super)` | the code type's module |
| `pub(crate)` | `pub(crate)` | the crate |
| `pub` | `pub` | anywhere the code type is |

`pub(super)` in the included module is the code type's own module, which is what "private" means for a field of the code type. The compiler writes these visibilities. A view without a code type gives a field `pub` unless the view writes another.

## Building it

A code type is built like any element, except for `ui`: every other field starts at its `Default` (`attempts` at 0). Data a view needs arrives after it's built, through the handle or, later, the view-model (#82, #94). A hot reload keeps the node and its own fields: it builds the view's content from the file again under the same node and points `ui` at the new nodes, so what code set on the inner nodes is rebuilt from the file ([hot reload](../spec/technical_spec.md#hot-reload)).

`ui` has no default: its handles exist only once the view's nodes are built. The `UiType` derive gains a field setting for that, usable by any type: `#[ui(required)]`. The derive then writes `new(ui: View) -> Self`, with every other field as `Default` would write it, instead of `Default` and `new()`.

Such a type has no node to create from the tree alone, so `TypeInfo::new` becomes `Option<fn(&mut UiTree) -> NodeId>`, `None` for a type with a required field. Every other type keeps `Some`. The runtime loader creates a node with `TypeInfo::new` and then sets its members and builds its children from the source, so pointing it at `create` would build the compiled children a second time, and a view that only exists at run time has no compiled file to call.

The loader builds a code type the way the compiled `build` does instead, through `TypeInfo::from_view: Option<fn(&mut UiTree, &dyn Fn(&str) -> Option<NodeId>) -> Result<NodeId, Vec<ViewError>>>`. `#[ui_class]` passes the compiled module to the derive (`#[ui(view = login_view)]`), whose thunk calls the compiled `View::from_nodes(tree, lookup)`, then `LoginView::new(ui)`, then allocates the node; every other type keeps `None`, and so does every type without artic-registry's `access` feature, as `PropertyInfo::access` does. The same thunks fill `TypeInfo::rebind_view: Option<fn(&mut UiTree, NodeId, NodeId) -> bool>`, which copies the `ui` of one node of the code type into another (`View` is `Copy`), so a view rebuilt on a fresh node can keep its first node ([hot reload](../spec/technical_spec.md#hot-reload)), and returns `false`, changing nothing, when either node isn't of the code type. `from_nodes` looks each field up by its raw name (`email`, `r#type`), takes a typed handle with `UiTree::handle::<T>`, and returns a `ViewError` for every field with no node (`Missing`) or a node of another type (`WrongType`). The loader:

1. checks the file against the caller's expected code type before looking it up or creating any node. `load` requires a view without `x:Class`; `load_as::<T>` requires a view that names exactly `T`;
2. for a view with the expected code type, creates every element except the root and sets its values, children first, without linking the nodes.
3. finds the code type with `Registry::type_by_rust_path`, and reports "`<path>` isn't a registered type" at the code type when the registry doesn't hold it (its crate isn't linked into the app), and "`<path>` isn't a view's code type" when it holds it without `from_view` (a type `#[ui_class]` didn't make, such as an element; artic-view-loader turns `access` on, so every code type it can find has `from_view`). When nothing failed so far, it calls `from_view` with a lookup over the view's names, reporting a missing field at the code type and a node of another type at its name;
4. sets the root's properties on the code-type node through the root type's property access, then sets the attached properties. It then links each element's children, parents first. The root's children go through the code type's own content. If it refuses them, the error says the code type takes the content of the root its view was compiled with. If step 3 cannot build the expected code type, the loader checks both kinds of properties on a temporary node of the root's own type, reports any errors and frees it without adding children.
5. returns `LoadedView { root, names, code_type: Some(info) }`, or frees every node it created on any error.

The view checker reports "`LoginView` can't be created from markup: it's built from its own view" for a code type used as an element, at the element, for every UI language, so a compiled view and a loaded one both refuse it; any other type whose `new` is `None` is reported as "`X` can't be created from markup", with a help line saying it has a `#[ui(required)]` field. The checker tells a code type by its `TypeInfo::from_view`, which is filled only with artic-registry's `access` feature; a registry built without it, such as a build script's that links a library's code type, gives that code type the second message, which still holds, since its required field is `ui`.

`#[ui_class]` writes both:

```rust,ignore
impl LoginView {
    /// Builds the view in `tree`: every node of `login.xaml`, with this type at the root.
    pub fn create(tree: &mut UiTree) -> Handle<LoginView> {
        login_view::build(tree)
    }
}
```

`create`, not `build`, since `build(self, tree)` is already the builder's last call. A compiled view using `LoginView` as an element is later work (below).

The compiled `build` constructs the code type as the root:

```rust,ignore
// $OUT_DIR/views/src/views/login.rs
pub fn build(tree: &mut UiTree) -> Handle<crate::views::login::LoginView> {
    let __e0 = ::artic::controls::TextBox::new().build(tree);
    let __e1 = ::artic::controls::Button::new().content("Sign in").build(tree);
    let __e2 = ::artic::controls::StackPanel::new()
        .spacing(8.0_f32)
        .children([__e0.id(), __e1.id()])
        .build(tree);
    crate::views::login::LoginView::new(View { email: __e0 })
        .margin(::artic::layout::Thickness::uniform(16.0_f32))
        .child(__e2)
        .build(tree)
}
```

## How the compiled file names the code type

The code type's path is the root's Rust type, at the module that defines it, as `module_path!()` gives it: `src/views/login.rs` defines `app::views::login::LoginView`, and a re-export such as `app::views::LoginView` doesn't match. The compiler reads `x:Class="app::views::login::LoginView"` as a path and replaces its first segment, the crate, with `crate`: generated code is included in that crate, since a code type lives in the crate its view is compiled into. The compiler doesn't check that segment itself. A build script knows its package's name, not the name of the library target, which `[lib] name` can change; the assertion below compares the whole path against `module_path!()`, which has the crate's real name, so a wrong crate fails there.

The root's members resolve through the element the document's root names, `UserControl`, which the code type mirrors. The code type itself isn't in the build script's registry, since it's defined in the app crate ([which types a view can use](xaml-compiler.md#which-types-a-view-can-use)).

Two checks keep the struct and the file together:

- rustc checks the path: a code type that doesn't exist, or isn't a type with that `View`, fails to compile.
- The compiled file states its code type, `pub const CODE_TYPE: Option<&str> = Some("app::views::login::LoginView");`, or `None` without one. `#[ui_class]` adds a constant assertion comparing it with `concat!(module_path!(), "::LoginView")` through a `const fn` that compares the bytes, since `==` on `&str` isn't usable in a constant, whose message is a literal naming the source file and the expected path: "`src/views/login.xaml` must name `app::views::login::LoginView` as its code type". The macro knows no UI language, so the message doesn't spell the attribute.

## The file argument

`#[ui_class("login.xaml")]` names the view relative to the file the struct is in, as `include_str!` does. The macro finds that file with `Span::local_file` and makes the path relative to the crate (`src/views/login.xaml`). rust-analyzer doesn't say which file a macro is expanded in, so there the macro takes the one compiled view under `$OUT_DIR/views` whose path ends with the argument's, and reports none or several in the editor; rustc builds always resolve the path exactly.

`compile_dir` writes each view at its path in the crate: `$OUT_DIR/views/src/views/login.rs`, where it writes `$OUT_DIR/views/login.rs` today for `compile_dir("src/views")`. That is the same path its header and diagnostics already show, so the macro needs nothing else to find the compiled file. A view in a directory outside the crate keeps its path relative to that directory and can't have a code type, since the macro's path is always inside the crate. A missing compiled file is the macro's error, at the string: "no compiled view for `src/views/login.xaml`: the file doesn't exist, or the build script's `compile_dir` doesn't cover it".

## Where each piece lives

`#[ui_class]` doesn't know XAML. It includes a compiled file, adds the `ui` field and the element, and checks `CODE_TYPE`, so any UI language whose compiler writes the same `View` (with its `from_nodes`) and `build` shape works with it. The compiled file also writes `Root` and `Members`, and the macro takes the root's content and kind from them ([facade design](facade.md#3-a-code-type-on-an-application)).

| Piece | Crate |
| --- | --- |
| `#[ui_class]`, `#[ui(required)]`, `#[ui(view = ..)]` and its `from_view` and `rebind_view` thunks | `artic-macros`, re-exported as `artic::ui_class` |
| `TypeInfo::new` as an `Option`, `TypeInfo::from_view`, `TypeInfo::rebind_view`, `ViewError` | `artic-registry` |
| `UiTree::handle::<T>`, the checked typed handle `from_nodes` takes | `artic-core` |
| Building the code type in the root's place at run time, `LoadedView::code_type` | `artic-view-loader` |
| `ElementImpl`'s fill default | `artic-element` |
| Code type, field visibility, `CODE_TYPE`, the root as the code type, `View::from_nodes`, the output path | `artic-view` and `artic-view-compiler` |
| Reading `x:Class` and `x:FieldModifier` into the code type and field visibility | `artic-xaml-lang` |

#325 moved the view model, Rust emission, member resolution and `compile_dir` into neutral crates before #52's compiler changes, so the code type and field visibility land in the neutral model the first time, and only their XAML spellings land in the XAML crate.

## What is reported

| Problem | Reported by | Where |
| --- | --- | --- |
| `x:Class` on an element other than the root | compiler | the attribute |
| A code type on a root without `code_type_root` | compiler | the root element |
| `x:Name` on the root of a view with a code type | compiler | the attribute |
| A field visibility other than `pub` or `pub(crate)` | compiler | the attribute |
| A field visibility on an element without a name | compiler | the attribute |
| The file and the struct name different code types, including another crate, or the file names none | `#[ui_class]`'s assertion | the struct, naming the `.xaml` |
| An item beside the struct already named like its module (`login_view`) | rustc, as a duplicate name | the struct |
| No compiled file, a crate without a build script, or a view outside the crate | `#[ui_class]` | the path string |
| A type whose `TypeInfo::new` is `None` used as an element: a code type as built from its own view, any other type with a help line saying it has a required field | view checker | the element |
| A view passed to `load` declares `x:Class` | runtime loader | the `x:Class` value |
| A view passed to `load_as::<T>` declares a different code type | runtime loader | the `x:Class` value |
| A view passed to `load_as::<T>` omits `x:Class` | runtime loader | the root's type name |
| A code type the registry doesn't hold (its crate isn't linked), or a registered type that isn't a code type (no `from_view`) | runtime loader | the code type |
| A field of the code type the loaded view names no node for | runtime loader | the code type |
| A name whose node isn't of its field's type | runtime loader | the name |
| A root value its type refuses, also when the code type can't be built (checked on a node of the root's type) | runtime loader | the value |
| A root child the code type's content refuses | runtime loader | the child |
| A struct with generics, a tuple struct, a field named `ui` or `child`, or a field of its own marked `#[ui(required)]` | `#[ui_class]` | the struct or the field |

## Not in this design

- Event handlers, the handler table and `view_model::<T>()`: #82.
- A code type as an element in another compiled view: a compiled view uses only build-dependency types (D1 of the compiler), so a library's code type in an app's view is the case, and the compiler would emit `create` for it. A later issue.
- `App` opening its first window from a code type: #55, in the [facade design](facade.md).

## Testing

- `artic-element`: an element with no `ElementImpl` methods fills its box with its children; `UserControl` and `Surface` layouts are unchanged.
- `artic-macros`: the expansion, snapshot-tested with the struct's file and `OUT_DIR` passed in; trybuild for what the macro reports before it reads a file (a field named `ui` or `child`, generics, a tuple struct, a view outside the crate).
- `artic-registry`: a type with a required field registers `new: None`; every other type `Some`; `with_from_view` sets `from_view` and `with_rebind_view` sets `rebind_view`, which the derive fills only with `access`; `rebind_view` copies one node's `ui` into another and refuses a node of another type or a freed one.
- `artic-core`: `UiTree::handle::<T>` for a node of that type, of another type, and a freed node.
- `artic-view-loader`: a hand-registered code type built in the root's place, with the root's property set on it, its child under its content, its descriptor in `LoadedView::code_type` and the names still listed; an unregistered code type, a missing name, a name of the wrong type, an unknown named element (only its type reported), a refused value before and after the code type, and a child the code type refuses, each freeing every node.
- The view compiler (`artic-view`, `artic-view-compiler`) and `artic-xaml-lang`: snapshots of a view with a code type and field visibilities; each new diagnostic.
- The fixture app (`crates/artic-xaml-lang/fixtures/app`) gains a code type:
  - `build_returns_code_type_root`: `create` returns the code type at the root of the tree, with the view's root content as its child;
  - two named nodes resolve to the right nodes;
  - a `pub(crate)` handle is reachable from another module, and a default one from the code type's module;
  - `from_nodes` and the registry's `from_view` fill every field, report a missing name, a node of another type and a field named by a keyword (looked up raw);
  - `artic::xaml::Loader` loads `login.xaml` at run time with the same node types and names as `create`, and `benches/load.rs` times it.
- `artic-xaml-lang`'s `code_type_errors`: trybuild's projects have no build script, so failures that need a compiled view build a small app under the target directory with `cargo check` and compare its errors with `.stderr` files: a mismatched or missing `x:Class`, a view that wasn't compiled, and a default handle read from another module.

## Changes to other documents and issues

| Where | Change |
| --- | --- |
| Spec §9 | the sample uses `self.ui.email`; the code type is the root element, not a `UserControl` owning `Self`; `create(&mut UiTree) -> Handle<Self>` |
| Spec §4 | `x:Name` adds a field to the view's `ui`; `x:FieldModifier` sets that field's visibility |
| `dsl.md` §9 | code type and field visibility point here |
| `xaml-compiler.md` | "recorded for #52" and the wrapper question point here; `View` has no `root` for a view with a code type; `compile_dir` writes each view at its path in the crate (its doc comment in `dir.rs` changes with PR 3) |
| `builder-api.md` | the sample is the compiled `build`, with the code type at the root |
| `element.md` | `ElementImpl`'s defaults fill the box |
| `dsl.md` §3, `loader-values.md`, `value-objects.md` | `TypeInfo::new` is an `Option`; they change with PR 4, since `dsl.md`'s sample is a doctest |
| `surface.md` | the sample's `Application` has no `x:Class`, which needs a code type on an `Application` root (#55) |
| Doc comments in code | change with the PR that changes the code: `ElementImpl`'s defaults (PR 2), the compiler's `View` and `dir.rs` (PR 3), the `UiType` derive's `Default` and `#[element]` (PR 4) |
| #52 | "an `x:Name` colliding with a user field" leaves the criteria; `build_returns_user_control_root` becomes `build_returns_code_type_root` |

## Pull requests

| PR | Contents |
| --- | --- |
| 1 | this document and the changes above |
| 2 | `ElementImpl`'s fill default; `UserControl` and `Surface` lose their layout methods |
| 3 | `artic-view` and `artic-view-compiler`: code type and field visibility, the root as the code type, `CODE_TYPE`, output paths relative to the crate, the diagnostics above; XAML reads `x:Class` and `x:FieldModifier` into them |
| 4 | `#[ui(required)]`, `TypeInfo::new` as an `Option`, `#[ui_class]`, the facade's `artic::ui_class`, the fixture app's code type and the trybuild cases; closes #52 |

#325 moved the neutral pieces out of the XAML crates, so PR 3 can start.
