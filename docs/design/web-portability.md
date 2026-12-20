# Design: web portability

Issue: #198. Spec: §1 (goals, D29, which reverses D24), §10 (`Host`), §11 (runtime-agnostic contract). Milestone: M8 Web.

artic ships a web host in v1 (D29): the `artic-web` host and the `artic-vello` renderer on WebGPU, with `artic-vello-webgl` (`vello_gpu` on WebGL2) where WebGPU is missing. App code doesn't change for it. Two things keep it so: the app-facing crates compile for `wasm32-unknown-unknown`, checked by the `Wasm` CI job, and every app-facing API that a browser can't serve as it stands has an issue that owns the gap. This page lists both.

## What the `Wasm` job checks

The job runs `cargo check --target wasm32-unknown-unknown` on each of these crates on its own, since Cargo unifies the features of the crates one command checks and a crate could pass only because another one turned a feature on:

| Crate | Notes |
| --- | --- |
| `artic-core` | |
| `artic-diagnostics` | |
| `artic-ident` | |
| `artic-i18n` | |
| `artic-layout` | |
| `artic-text` | `fontique` has no system font source on wasm; see font loading below. |
| `artic-xaml` | |

A `cargo check` catches a dependency that doesn't compile for the target. It doesn't catch one that compiles and fails at run time: `std::thread::spawn` and `std::time::Instant::now` both compile and fail in a browser. Those are in the audit below. Backend crates that do compile for wasm, `winit` and `wgpu` among them, are kept out of the portable crates by the `cargo deny` bans in `deny.toml`, which the `Deny` job enforces: only `artic-winit` reaches `winit`, directly or through `accesskit_winit`, only `artic-vello` reaches `vello`, and only `vello` depends on the `wgpu` crate. The bans name crates, so a crate that took one of wgpu's own parts (`wgpu-core`, `wgpu-hal`, `wgpu-types`) directly would get past them. #461 adds bans that keep `web-sys` and `wasm-bindgen` out of the portable crates, and #462 keeps `vello_gpu` in `artic-vello-webgl`.

## Not checked yet

| Crate | Why | Owner |
| --- | --- | --- |
| `artic-registry` | `UI_TYPES` is gathered with `linkme`, which has no wasm32 support (`distributed_slice is not implemented for this platform`). | #241, #459 |
| `artic-element` | `ELEMENT_TYPES`, which layout and the runner read at run time to find a node's `Element`, is a `linkme` slice too. | #241, #459 |
| `artic`, `artic-render`, `artic-style`, `artic-controls`, `artic-theme`, `artic-view`, `artic-view-loader`, `artic-platform` | They depend on `artic-registry` or `artic-element`; `artic-render` derives `UiType` on its brushes, which are value types. | #241, #459 |

#459 gives both slices a wasm mechanism, and these crates join the job.

Native-only by design, and never checked: `artic-winit` (a backend adapter, [architecture](../architecture.md)), `artic-launch` (the desktop launcher, which depends on `artic-winit` and `artic-vello` on every target), `artic-view-compiler` and `artic-xaml-lang` (build scripts), `artic-macros` (a proc macro, which runs on the build machine), `artic-cli`, `artic-lsp`, and the test and example crates. `artic-web` and `artic-vello-webgl` are the browser-only adapters. `artic-vello` runs on WebGPU in browsers, and #460 adds it to the job.

## Audit of the app-facing APIs

| API | Status on the web | Owner |
| --- | --- | --- |
| Entry point | Ready. `Host::run` takes a `'static` app and may return at once: a host whose loop can't block installs its callbacks and returns `Ok(())`. A web launcher is an `async` start function, since the GPU opens asynchronously. | #39 (closed), #461 |
| Renderer construction | Not built. `artic_vello::Renderer::new()` blocks on `pollster`, which hangs a browser's main thread; an async constructor is needed. | #460 |
| Frame time | Ready. `AppHandler::frame` gets a `Duration` from the origin of the host's clock, never an `Instant`, which panics on `wasm32-unknown-unknown`. `artic-winit`'s driver uses `Instant`, which is fine there, since it never runs on the web. | #39 (closed) |
| Font loading | Not reachable. `Engine::with_fonts` takes font bytes and needs no file system, but `artic::run` always builds `Engine::system()`, which finds no fonts in a browser. | #469 |
| Clipboard | Not built. Reading is async, a `Task` (§12, #91). | #91, #465 |
| File dialogs | Not built. The result is a `PickedFile` handle, not a path (#157). | #157, #172, #468 |
| Default `BlockingSpawner` | Not built. A default pool of threads fails on `wasm32-unknown-unknown`, which has none; a web host needs another default. | #80, #467 |
| Timers | Not built. They must read the host's time, as frames do, not `Instant::now`. | #79, #467 |
| File paths in resource loading | Not built. `Image` sources and `ResourceDictionary` sources must load through the host, not `std::fs`, which has no files in a browser. | #71, #111, #471 |
| Type registry and element lookup | Not on wasm: `linkme` (above). | #241, #459 |
| Hot reload | Not built. `notify` watches files the browser doesn't have; the dev server watches them instead. | #63 (closed), #472 |
| Panics | A panic aborts the wasm instance: nothing unwinds, so the app stops. The web host logs the message. | #461 |
