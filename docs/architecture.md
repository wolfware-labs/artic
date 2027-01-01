# Architecture

artic is a Cargo workspace of layered crates. This document is the reference for which crate may depend on which. The design behind each crate is in the [technical spec](spec/technical_spec.md).

## Seams

An app picks three things. Each sits behind an interface no layer below it knows the other side of.

| Seam | Interface | v1 |
| --- | --- | --- |
| Host | `Host` in `artic-platform` | `artic-winit` |
| Renderer | `Renderer` in `artic-render` | `artic-vello` |
| UI language | `Document` and `Language` in `artic-view`, over the registry and the tree, as [the contract](spec/dsl.md) states | XAML: `artic-xaml`, `artic-xaml-lang` |

No crate below a UI language depends on it or names it. `scripts/check-ui-neutral.sh` checks where crates can name XAML or write its `x:` directives.

- The XAML crates (`artic-xaml`, `artic-xaml-lang`), `artic-lsp` and `artic-cli` work with the language directly.
- The facade names it in its `xaml` module, hot reload, tests and benches. The check also allows the lines that declare and document its features, enable them for tests and connect the runner and generated code to hot reload.
- `docs-check` lists every document, including those about XAML.
- Apps can use XAML. In `artic-examples`, `hello` compiles its view in the build script and `loaded` reads its view at run time. The manifest enables `xaml-compiler` on the build dependency, forwards `xaml-runtime` to `artic` and requires that feature for `loaded`.

## Layers

A crate's layer is its depth: one more than the deepest artic crate it depends on, planned dependencies included, and 0 for a crate with none. So a crate depends only on crates in lower layers, and crates in the same layer never depend on each other.

| Layer | Crates | Role |
| --- | --- | --- |
| 0 | `artic-core`, `artic-diagnostics`, `artic-ident`, `artic-test-fonts` | Foundations with no artic dependencies: the reactive core, tree and text editor, spans and diagnostics, Rust identifier rules, and the test font |
| 1 | `artic-macros`, `artic-registry`, `artic-i18n`, `artic-xaml` | The proc macros, type metadata, localization, the XAML parser |
| 2 | `artic-layout`, `artic-style`, `artic-view` | Geometry, layout and text values; styling; the view every UI language reads into, and its checks |
| 3 | `artic-render`, `artic-text`, `artic-view-compiler`, `artic-view-loader`, `artic-xaml-lang` | The `Renderer` seam and scene; text shaping and fonts; the compiler and the runtime loader every UI language uses; XAML as a UI language |
| 4 | `artic-element`, `artic-vello`, `artic-lsp` | The `Element` trait, its contexts and the property groups every control has; the default renderer adapter; the language server |
| 5 | `artic-controls`, `artic-platform`, `artic-cli` | Controls, the `Host` seam and frame pipeline, and the CLI |
| 6 | `artic-theme`, `artic-test`, `artic-winit` | The default theme, test utilities, and the default host adapter |
| 7 | `artic` | The facade that apps depend on |
| 8 | `artic-launch` | The desktop launcher |
| outside | `artic-examples`, `artic-launch-fixture-app`, `artic-launch-fixture-renamed`, `artic-registry-fixture-a`, `artic-registry-fixture-b`, `artic-registry-linking`, `artic-xaml-compiler-fixture-app`, `artic-xaml-compiler-fixture-controls`, `artic-xaml-compiler-fixture-docking`, `artic-xaml-conformance`, `artic-xaml-hot-reload-caller`, `docs-check` | Test-only packages, `publish = false`: the examples, the fixtures and docs-check |

## Launchers

Only the crates listed here may depend on adapters within the layers. No crate in the layers may depend on a launcher, even for tests.

| Launcher | Target |
| --- | --- |
| `artic-launch` | Windows, macOS and Linux |

## Dependency graph

Arrows point from a crate to its dependency. A dotted arrow is optional (named by its feature) or planned.

```mermaid
flowchart TD
  launch[artic-launch] --> artic
  launch --> winit
  launch --> vello

  artic -. planned .-> theme[artic-theme]
  artic --> controls[artic-controls]
  artic --> platform[artic-platform]
  artic --> text[artic-text]
  artic -. xaml .-> xaml
  artic -. view-compiler .-> viewc[artic-view-compiler]
  artic -. xaml-compiler / xaml-runtime .-> lang
  artic -. view-loader .-> loader

  theme -. planned .-> controls
  theme -. planned .-> styles[artic-style]

  controls --> element[artic-element]
  controls -. planned .-> styles

  platform --> element

  element --> render[artic-render]

  test[artic-test] --> platform
  test -. planned .-> styles
  test --> text
  test --> fonts[artic-test-fonts]

  winit[artic-winit] --> platform
  vello[artic-vello] --> render

  cli[artic-cli] -. planned .-> lsp[artic-lsp]
  lsp -. planned .-> lang[artic-xaml-lang]

  render --> layout[artic-layout]
  render --> registry[artic-registry]
  render --> macros[artic-macros]
  text --> layout
  styles -. planned .-> registry
  viewc --> view[artic-view]
  loader[artic-view-loader] --> view
  lang --> view
  view --> registry
  view --> diagnostics
  lang --> xaml[artic-xaml]
  xaml --> diagnostics[artic-diagnostics]

  registry --> core[artic-core]
  layout --> core
  layout --> macros
  macros --> ident[artic-ident]
  xaml --> ident
  view --> ident
  i18n[artic-i18n] -. planned .-> core
```

The graph omits edges that a lower edge already implies (for example `artic-controls -> artic-core`). The full list of direct dependencies:

| Crate | Depends on | Dev-dependencies |
| --- | --- | --- |
| `artic-core` | none | none |
| `artic-macros` | `artic-ident` | `artic-core`, `artic-element`, `artic-registry` |
| `artic-diagnostics` | none | none |
| `artic-ident` | none | none |
| `artic-xaml` | `artic-diagnostics`, `artic-ident` | none |
| `artic-test-fonts` | none | none |
| `artic-registry` | `artic-core` | `artic-macros` |
| `artic-layout` | `artic-core`, `artic-macros` | none |
| `artic-i18n` | `artic-core` (planned #169) | none |
| `artic-render` | `artic-core`, `artic-layout`, `artic-macros`, `artic-registry` | none |
| `artic-text` | `artic-layout` | `artic-test-fonts` |
| `artic-style` | `artic-core` (planned #106), `artic-registry` (planned #106) | none |
| `artic-view` | `artic-registry`, `artic-diagnostics`, `artic-ident`, `artic-core` (feature `testing`) | none |
| `artic-view-compiler` | `artic-core`, `artic-view`, `artic-registry`, `artic-diagnostics`, `artic-ident` | `artic-core`, `artic-view` |
| `artic-view-loader` | `artic-core`, `artic-view`, `artic-registry`, `artic-diagnostics` | `artic-macros`, `artic-view` |
| `artic-xaml-lang` | `artic-xaml`, `artic-view`, `artic-registry`, `artic-diagnostics`, `artic-ident` | `artic`, `artic-core`, `artic-macros`, `artic-view-compiler` |
| `artic-element` | `artic-core`, `artic-registry`, `artic-layout`, `artic-render`, `artic-macros` | `artic-core`, `artic-registry`, `artic-text` |
| `artic-controls` | `artic-core`, `artic-registry`, `artic-layout`, `artic-render`, `artic-element`, `artic-style` (planned #106), `artic-macros` | `artic-diagnostics`, `artic-registry`, `artic-test`, `artic-view`, `artic-view-loader` |
| `artic-platform` | `artic-core`, `artic-layout`, `artic-render`, `artic-element` | `artic-core`, `artic-element`, `artic-test-fonts`, `artic-text` |
| `artic-cli` | `artic-xaml` (planned #197), `artic-xaml-lang` (planned #197), `artic-lsp` (planned #197) | none |
| `artic-lsp` | `artic-xaml` (planned #184), `artic-xaml-lang` (planned #184) | none |
| `artic-theme` | `artic-controls` (planned #116), `artic-style` (planned #116) | none |
| `artic-test` | `artic-core`, `artic-layout`, `artic-render`, `artic-text`, `artic-test-fonts`, `artic-element`, `artic-platform`, `artic-registry`, `artic-style` (planned) | `artic-element`, `artic-render` |
| `artic-winit` | `artic-render`, `artic-platform` | `artic-core` |
| `artic-vello` | `artic-core` (feature `testing`), `artic-layout`, `artic-render` | `artic-controls`, `artic-core`, `artic-element`, `artic-test`, `artic-test-fonts`, `artic-text` |
| `artic-launch` | `artic`, `artic-macros`, `artic-winit`, `artic-vello` | none |
| `artic` | `artic-core`, `artic-element`, `artic-layout`, `artic-render`, `artic-controls`, `artic-macros`, `artic-registry`, `artic-platform`, `artic-text`, `artic-style` (planned #106), `artic-theme` (planned #106), `artic-xaml` (feature `xaml`), `artic-view-compiler` (feature `view-compiler`), `artic-diagnostics` (feature `view-compiler`, feature `view-loader`), `artic-xaml-lang` (feature `xaml-compiler`, feature `xaml-runtime`), `artic-view-loader` (feature `view-loader`) | `artic-test` |

## Rules

- `artic-controls` does not depend on `artic-platform`. Raw input types live in `artic-core`, the routed input events and their arguments in `artic-element`, and the facade connects the platform host to the tree in `artic::run`. Controls stay testable without a window and portable to every target, the browser included (D29).
- The `Element` trait and its contexts (`RenderCx`, `HitTestCx`, `EventCx`, `AccessCx`) live in `artic-element`, together with gesture recognizers. `Application` and `Surface`, the roots the host presents, live there too, with the `Desktop` attached properties, so `artic-platform` reads them directly ([surface design](design/surface.md)). Controls implement `Element`; the platform host drives any `dyn Element` without knowing the concrete controls. The property groups every control has (`Layout`, `Appearance`, `Interaction`, `Identity`) live there too, so a control library outside artic doesn't need `artic-controls` and its built-in controls; `#[element]` stays with the macros.
- `artic-layout` defines `Layoutable`, `MeasureCx`, `ArrangeCx` and `LayoutManager` over `Layoutable`; `Element` extends `Layoutable`, so layout never names `Element`. Text measurement reaches layout through `TextEngine`, a trait defined in `artic-layout` and implemented by `artic-text` with `parley`, the same for every renderer. The shaped `Paragraph` is an `artic-layout` type too, so the scene carries it and renderers draw it without depending on `artic-text` ([text design](design/text.md)).
- `artic-platform` owns the frame pipeline: the dispatcher, layout, the lifecycle events raised from its results ([design](design/lifecycle-events.md), #76), the accessibility pass ([design](design/accessibility.md), #54), scene build and render, and the style pass (a hook the facade registers, #110) to come. Stages that need crates the platform cannot see, such as the style pass or OS theme → root pseudo-classes, will be registered as hooks by the facade. The platform never depends on `artic-style`, `artic-controls` or `artic-theme`.
- Tree behaviors that call `Element` (routed-event dispatch, hit testing, focus navigation) live in `artic-element`; `artic-core` keeps only the data types they use.
- OS services that controls use (clipboard, IME requests, cursor) are traits in `artic-core`. Hosts provide them as capabilities on `HostContext` ([host design](design/host.md)), the facade will register them once their traits exist, and controls reach them through their context or app services, never through the `Host`.
- Code that needs concrete controls but serves the runtime or tooling (hot-reload overlay and state restore, debug overlay) lives in the facade.
- Test data that a crate below `artic-test` needs too, such as the test font, lives in a data-only crate with no dependencies (`artic-test-fonts`), not in `artic-test`, so the crate's tests can use it without a cycle.
- The two unpublished packages under `crates/artic-launch/fixtures/` sit outside the layers. The app uses `artic` and `artic-launch` as its only normal dependencies. The second package renames the launcher to `desktop` to check the generated paths.
- The crates under `crates/artic-registry/fixtures/` are test-only (`publish = false`) and sit outside the layers. Two register two UI types each (`Alpha` or `Beta`, and `Twin`); `artic-registry-linking` holds the tests that check which of them reach the registry.
- `crates/artic-examples` is test-only (`publish = false`) and sits outside the layers. Its examples (`frames`, `smoke`, `primitives`, `hello`) and the `stress` binary run artic through the `winit` host and the `vello` renderer, which only launchers in the layers may depend on.
- The crates under `crates/artic-xaml-lang/fixtures/` are test-only (`publish = false`) and sit outside the layers: `app` compiles its views through the facade, its map names `controls` and `docking`, and `conformance` compares each fixture through the compiler and the runtime loader. `hot-reload-caller` calls `hot_reload!` with only the facade's `xaml` feature and no dev-dependencies. Building it alone checks the feature set an app gets by following the docs.
- `artic-macros` is a proc-macro crate that depends only on `artic-ident`. The code it generates names `artic::__private`, `artic_registry::__private` or, for `UiEnum`, `artic_core::__private`, whichever the calling crate depends on. The desktop entry attribute uses the caller's name for `artic-launch` to reach its `__private` module.
- Dev-dependencies follow the layers too, except the edges in the table below.
- Rust identifier rules (snake, screaming snake and Pascal case, keywords, path segments, what an identifier is, and how a name is written as one) live in `artic-ident`, below every crate that writes Rust from a name, so each converts and checks a name the same way.
- Spans and diagnostics live in `artic-diagnostics`, below every UI language, so `artic-style` can report selector errors with spans without naming one.
- `crates/docs-check` is test-only (`publish = false`) and sits outside the layers, like the registry fixtures. It compiles the Rust code in the documents.
- `fuzz/` is a cargo-fuzz workspace of its own, not a member of the root workspace, and sits outside the layers (`publish = false`). Its targets call the public entry points of `artic-xaml` and of the facade's `xaml-runtime` loader, as an app does. A pinned nightly builds it in the `Fuzz` job, and its `Cargo.lock` keeps the root lock's version of every package both hold ([CONTRIBUTING](../CONTRIBUTING.md#fuzzing)).
- `artic-xaml` does not depend on the registry. Type references stay unresolved in the infoset, so parser tests need no registry.
- An app links the runtime loader (`artic-view-loader`, and `artic-xaml-lang` for XAML) only when it enables the facade's `view-loader` feature, which `xaml-runtime` turns on and which `artic::xaml::Loader` builds on; `xaml-hot-reload`, which turns `xaml-runtime` on and adds the view file watcher (`notify`), is for development builds. Compiled views never touch the loader.
- The facade adds a UI language through an opt-in feature such as `xaml`. Its default features add none. Host and renderer selection belongs to launchers. The desktop launcher `artic-launch` chooses `artic-winit` and `artic-vello`. The facade depends on a crate only to re-export it or to use it in its own code, `artic::run`, which builds the `Runner` of `artic-platform` with the text engine of `artic-text`; an app never names either.
- App-facing crates stay free of native-only dependencies, so the same app crate runs in a browser (D29, which keeps D24's rules). The `Wasm` CI job checks them; [web portability](design/web-portability.md) lists the crates it checks and the gaps left.
- Backend adapters (`artic-winit`, `artic-vello`, the planned web adapters `artic-web` and `artic-vello-webgl`, and any third-party adapter) depend only on the public API of `artic-render` and `artic-platform`. Each target's launcher names its host and renderer ([backend design](design/backends.md)). `artic-render` and `artic-platform` have no backend dependencies (`wgpu`, `vello`, `winit` and the OS crates live in adapters). Examples that need both a host and a renderer live in `artic-examples`, so no adapter depends on another. The tables above list the crates in the workspace today; the web adapters join them when #461 and #462 add them.

### Dev-dependencies against the layers

| Crate | Dev-depends on | Why |
| --- | --- | --- |
| any crate | `artic-test` | Tests use its headless layout, scenes and test text engine, as long as `artic-test` doesn't depend back on the crate. Control tests use it today; theme and language-server tests will, with `TestHost` (#101). |
| `artic-macros` | `artic-element`, `artic-registry` | Its own tests use crates that use the macros. Cargo allows the loop: `artic-macros` itself depends only on `artic-ident`. |
| `artic-registry` | `artic-macros` | Its tests derive the types they register. |
| `artic-vello` | `artic-controls`, `artic-element` | Control goldens belong to each renderer ([golden images](design/golden-images.md)). |
| `artic-xaml-lang` | `artic`, `artic-view-compiler` | Its snapshots pin the facade's real paths (`xaml`, `view-compiler`). Cargo allows the loops: `artic-xaml-lang` depends on neither, and the facade depends on it only with `xaml-compiler`. |

## Why this differs from the original §2 diagram

The first version of the spec drew `artic-core -> artic-layout -> artic-controls -> artic-style/platform/render`. Read with the stated arrow direction, that makes the core depend on layout and layout depend on controls, which contradicts "each layer depends only on the ones below it". The graph above is the corrected version, and the spec now points here.

## Checking the graph

```sh
cargo test -p docs-check --test layers
```

The test reads `cargo metadata` and the tables above, and fails on an edge one side has that the other lacks, a crate whose layer isn't its depth, a dev-dependency against the layers that the exceptions table doesn't list, a layered crate that depends on a launcher or reaches an adapter without a Launchers entry, and a facade dependency that adds a seam's crate by default; the facade's library denies rustc's `unused_crate_dependencies`, so a dependency it neither re-exports nor uses fails its build. It also checks the README's table of crates and layers. `cargo deny check bans` keeps `winit`, `vello` and `wgpu` in their adapters. A pull request that adds an edge updates this document in the same change.
