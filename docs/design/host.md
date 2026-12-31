# Design: the host seam

Issue: #39. Builds on: the [backend seams](backends.md) (#240), `artic-render`'s `Target` and `Renderer` (#33, #34), the `Dispatcher` (#16). Unblocks: #40 (frame pipeline), #48 (surface roots), #73 (input), #79 (cross-thread posting), #101 (`TestHost`), #141 and #142 (mobile hosts).

A **host** drives the screen: it owns the event loop, reports surfaces and events to artic, draws frames when artic asks, and wakes up when work is posted from another thread. The [backend design](backends.md) fixed the roles; this document fixes the traits a host adapter implements and calls, and the first adapter, `artic-winit`, which opens real windows on Windows, macOS and Linux.

## 1. Who sees what

| Who | Writes | Sees |
| --- | --- | --- |
| App authors | `pub fn app() -> artic::App`, and a launcher: `artic::run(artic_winit::Host::new()?, artic_vello::Renderer::new()?, my_app::app())`, from a `main` that returns a `Result` ([facade design](facade.md)) | `artic::App`, `artic::run`, a host and a renderer |
| Host adapter authors (winit, SDL, a framebuffer, a browser) | `impl Host for MyHost`, calling an `AppHandler` from their loop | `Host`, `AppHandler`, `HostContext`, `SurfaceInfo`, `HostEvent`, `Waker`, `Clock` |
| artic (#40) | `Runner`, the frame pipeline's `impl AppHandler` ([frame design](frame.md)) | the same seam, from the other side |

`App` stays the app author's type. The seam is named `AppHandler`, after winit's `ApplicationHandler`, which plays the same role one level down, so adapter authors recognize it and the two never share a name.

## 2. The traits

All in `artic-platform`, which has no backend dependencies.

```rust,ignore
pub trait Host {
    /// Why the host's loop can fail, such as a lost connection to the display server.
    type Error: std::error::Error + Send + Sync + 'static;

    /// What kind of target the host offers, so `artic::run` can reject a renderer that can't draw
    /// on it before the loop starts.
    fn targets(&self) -> TargetKind;

    /// Runs the loop, calling `app` until it exits, and returns the host's own failure. A host
    /// whose loop can't block, such as a browser, installs its callbacks and returns `Ok(())` at
    /// once; the callbacks keep calling `app`.
    fn run(self, app: impl AppHandler + 'static) -> Result<(), Self::Error>;
}

pub trait AppHandler {
    fn started(&mut self, cx: &mut dyn HostContext, waker: Waker);
    fn woken(&mut self, cx: &mut dyn HostContext);
    fn idle(&mut self, _cx: &mut dyn HostContext) -> Option<Duration> { None }
    fn surface_changed(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, info: SurfaceInfo);
    fn surface_lost(&mut self, cx: &mut dyn HostContext, surface: SurfaceId, loss: SurfaceLoss);
    fn event(&mut self, cx: &mut dyn HostContext, event: HostEvent);
    fn frame(
        &mut self,
        cx: &mut dyn HostContext,
        surface: SurfaceId,
        target: Target<'_>,
        time: Duration,
    );
}

pub trait HostContext {
    fn request_frame(&mut self, surface: SurfaceId);
    fn exit(&mut self);
    fn clock(&self) -> Clock;
    fn windows(&mut self) -> Option<&mut dyn Windows> { None }
    fn accessibility(&mut self) -> Option<&mut dyn Accessibility> { None }
    // clipboard, text input, cursor, …: added by their issues, each defaulting to None
}

pub trait Windows {
    /// Opens a window; its surface arrives through `surface_changed`, or `surface_lost` if it
    /// couldn't be created.
    fn open(&mut self, desc: &WindowDesc) -> SurfaceId;
    fn update(&mut self, surface: SurfaceId, desc: &WindowDesc);
    fn close(&mut self, surface: SurfaceId);
}
```

- **A context on every call.** artic acts on the host only through the `cx` it's handed: asking for a frame, exiting, opening a window. This is winit's own rule (windows are created from `&ActiveEventLoop`, inside callbacks), and it needs no shared mutable state between artic and the host. `run` consumes the host, so the capabilities live on the context, not on `Host`.
- **Capabilities default to `None`.** A host implements what its target has; artic decides the fallback at each use ([backends §2](backends.md#capabilities)). A new capability is a new default method on `HostContext`, so existing adapters keep compiling. #39 implements `windows` and #54 `accessibility` ([accessibility design](accessibility.md)); clipboard (#91), IME (#90), color scheme (#118) and OS services (#172) arrive with their issues.
- **The target is lent only in `frame`.** `surface_changed` reports facts; `frame` is the moment to draw, with the window's handles (an `Arc` the renderer may clone) or a pixel buffer borrowed for that call. A renderer keys its swapchain on the `SurfaceId`, creates it the first time it sees the handles, and drops it on `surface_lost`, as `artic-vello` already does. A `Pixels` host hands a fresh buffer each frame and presents it after the call.
- **Every host supplies a clock.** `HostContext::clock` returns an `artic_platform::Clock`, a type that `artic-platform` re-exports from `artic-core`. Like `request_frame` and `exit`, `clock` is required because every host already keeps monotonic time for its frames. A reading is the time since an origin the host chooses. Every call returns a clock over the same source, so readings never go back across calls, and every frame's `time` counts from that origin.
- **Each frame carries its time.** `time` is monotonic, from the origin of the host's clock, and is the host's best estimate of when the frame will be presented, or now when the platform doesn't say. On a host that estimates presentation, `time` may be later than the host's clock reading taken during the call, so code that compares the two uses `saturating_sub`. Animations read it, so they follow the display rather than when the code happens to run. It's a `Duration` rather than an `Instant` because `Instant` panics on `wasm32-unknown-unknown`, and a browser's `requestAnimationFrame` timestamp converts to it directly, as do `CADisplayLink`'s and `Choreographer`'s.
- **`open` doesn't fail synchronously.** It returns the new id at once; the surface follows through `surface_changed`, or `surface_lost` if the window couldn't be created. A browser host, whose canvas may appear later, works the same way.

## 3. The data

| Type | Crate | Holds |
| --- | --- | --- |
| `WindowDesc` | `artic-platform` | `title: String`, `size: LogicalSize` with `Option<f32>` axes (`None`: the host picks), `chrome: Chrome`, `resizable: Axes`. The runner builds it, from a `Surface` ([surface design](surface.md), #48, which moved it from `artic-core` and added `Windows::update`); only the `smoke` example, a check of the host without the runner, builds one by hand. |
| `SurfaceInfo` | `artic-platform` | `size: PhysicalSize`, `scale: f32` (device pixels per logical unit), `display: DisplayId`, `refresh_rate: Option<f32>` (some platforms don't report it) |
| `SurfaceLoss` | `artic-platform` | why a surface went away: `Suspended`, reported again after `Resumed`, or `Gone`, closed, destroyed, never created or the loop exiting |
| `DisplayId` | `artic-platform` | an opaque id the host assigns per display |
| `HostEvent` | `artic-platform` | `#[non_exhaustive]` with `Pointer`, `PointerWheel`, `Key`, `TextInput`, `CloseRequested`, `Suspended`, `Resumed` and `AccessibilityRequested` (#54). Each event except `Suspended` and `Resumed` identifies a surface. |
| `Waker` | `artic-platform` | `Clone + Send + Sync`; `wake()` makes the host call `AppHandler::woken` on its loop. An adapter builds one with `Waker::new(hook)`, where `hook` is any `Fn() + Send + Sync + 'static` that wakes its loop. |
| `Clock` | `artic-core`, re-exported by `artic-platform` | `Clone + Send + Sync`. `now()` reads the time since the host's epoch. An adapter builds one with `Clock::new(read)`, where `read` is any `Fn() -> Duration + Send + Sync + 'static` that never goes back. |

`SurfaceId`, `PhysicalSize`, `Target` and `TargetKind` are `artic-render`'s, shared with the renderer seam.

`HostEvent` carries raw pointer, wheel, key and text input (#73). `artic-core` defines the payloads so controls can use them without a platform dependency. `artic-platform` re-exports them. Positions are physical pixels from the top left of the surface. At the layout boundary, `Point::from_physical` divides by the surface's scale. A wheel delta keeps its units until scrolling converts lines to pixels (#92). The runner hands each of them to the router of the surface the event names, unless the surface is unknown, a spare or suspended; a pointer or wheel event also waits for the surface's first `SurfaceInfo`, whose scale turns the position into logical pixels, while a key or text event routes before the first frame. The router raises the routed events of [input events](input-events.md), and the runner settles after each event, so a handler's write asks for a frame in the same call. A surface loss, suspended or gone, and the runner no longer showing a surface, closed or out of the `Application`, end every hover its router keeps, in the settle loop's pass ([lifecycle events](lifecycle-events.md) section 4): the host no longer says where the pointers are, so each hovered element gets its `PointerExited`, and the next event of a pointer starts its hover afresh. A surface the runner stops showing has its exits run in the settle loop, after the surfaces are reconciled, so a handler's writes and closes are caught by the loop's next pass.

`AccessibilityRequested` tells the app when a screen reader starts reading a window ([accessibility design](accessibility.md) §5). `ColorSchemeChanged` follows with #118, and `Back` and `MemoryWarning` with the mobile hosts. `#[non_exhaustive]` lets each land without breaking an adapter or a handler. The host reports surface facts (size, scale, display, refresh rate) through `surface_changed`.

`CloseRequested` asks; it doesn't close. artic decides, by closing the window through `Windows::close` (then `surface_lost` follows) or by exiting.

## 4. Waking and the dispatcher

A host builds its `Waker` in the loop. On the desktop, `artic-winit` uses winit's `EventLoopProxy`. When another thread calls `Dispatcher::post`, the wake hook calls the host's `Waker`. The host calls `AppHandler::woken` on its loop thread, where the runner drains the dispatcher's queues. The adapter needs no dispatcher dependency.

Before sleeping, the host calls `AppHandler::idle` after drawing requested frames. It does so only after `started` and before the loop begins exiting. A handler that wraps a runner should forward `idle` to support timers and background jobs. The default returns `None`, which lets the host wait for an event. If the host calls the handler again before sleeping to report a window that `idle` opened or closed, it takes another turn at once because the wake time may have changed.

The runner installs the host clock before its first drain. At idle it runs at most one background job and settles the changes. If background work remains it returns `Some(Duration::ZERO)` for another turn. Otherwise it returns the earliest registered timer deadline on the host clock, or `None`. A deadline is an absolute reading. When it arrives the host calls `woken` so the dispatcher can wake the waiting futures.

## 5. `artic-winit`

The desktop adapter sits at layer 6 and depends on `artic-platform`, `artic-render` and `winit`. It exports `Host` and `Error`. `Host::new() -> Result<Host, Error>` fails if the event loop can't be created, such as when no display is available. `Error` boxes winit's error as its `source()`. Only the hidden `testing` module for benchmarks exposes `winit` types.

A driver, generic over the event loop and window types, maps winit's `WindowId` to artic's `SurfaceId` and handles the events below. `host.rs` forwards winit's `ApplicationHandler` callbacks to the driver and implements its traits for winit's types.

| winit | `artic-winit` | `AppHandler` |
| --- | --- | --- |
| first `resumed` | hands over the `Waker`, which `run` built from the `EventLoopProxy` | `started(cx, waker)`; artic opens its first window through `cx.windows()`, and `surface_changed` follows |
| `suspended` | (mobile: the GPU surfaces are destroyed) until resumed, ignores frame requests, redraws and surface changes | `surface_lost(…, Suspended)` for each surface, in open order, then `event(Suspended)` |
| later `resumed` | (mobile: the surfaces are recreated) | `event(Resumed)`, then `surface_changed` for each surface, stopping if the handler asked to exit |
| `WindowEvent::Resized`, `ScaleFactorChanged`, `Moved` | rebuilds the surface's `SurfaceInfo`, with the current monitor as its `DisplayId` and its refresh rate | `surface_changed`, if anything differs from what was last reported |
| `WindowEvent::CursorMoved` | saves the physical position | `event(Pointer)` with `Move`, preceded by `event(Pointer)` with `Enter` on the first move or after `CursorEntered` |
| `WindowEvent::CursorEntered` | marks an enter pending until the next position | none |
| `WindowEvent::CursorLeft` | clears the last position and any pending enter | `event(Pointer)` with `Leave` at the last position, if known |
| `WindowEvent::MouseInput` | updates the held buttons | `event(Pointer)` with `Down(button)` or `Up(button)` at the last position, if known |
| `WindowEvent::MouseWheel` | keeps lines or physical pixels and reverses both signs so positive y scrolls down | `event(PointerWheel)` at the last position, if known |
| `WindowEvent::KeyboardInput` | maps the logical key and physical code to W3C names, keeps state and repeat, and skips synthetic presses | `event(Key)`, then `event(TextInput)` for a press whose text passes the text rule below |
| `WindowEvent::ModifiersChanged` | saves Shift, Control, Alt and Meta for pointer, wheel and key events | none |
| `WindowEvent::CloseRequested` | | `event(CloseRequested { surface })` |
| `WindowEvent::Destroyed` (the OS destroyed the window without a close request) | forgets the window | `surface_lost(…, Gone)` |
| `WindowEvent::RedrawRequested` | reads the current monitor again, then lends the window as `Target::Handles`, with a reading of the driver's clock (winit doesn't expose present times) | `surface_changed` if any fact changed, then `frame(cx, surface, target, time)`, unless the handler closed the window in that `surface_changed` |
| `user_event` (a `Waker` fired) | | `event(AccessibilityRequested { surface })` for each window a screen reader started reading (#54, [accessibility design](accessibility.md) §6), then `woken` |
| `about_to_wait` | `ControlFlow::WaitUntil` at the driver's start plus the returned deadline, or `ControlFlow::Wait` if there is no deadline or the addition overflows. The loop takes another turn at once if it called the handler to report a window that `idle` opened or closed. | `idle(cx)` |
| `new_events` with `StartCause::ResumeTimeReached` | takes the same wake path as `user_event` | `woken(cx)` after any accessibility requests |

- `artic-winit` reads each frame's `time` from the clock that `HostContext::clock` hands out, so both count from the driver's start.
- `cx.request_frame(id)` calls the window's `request_redraw()`, which schedules one `RedrawRequested` for that window; winit merges repeated requests. Scheduling isn't pacing: a handler that asks for the next frame from inside `frame` runs as fast as rendering allows unless something waits for the display. Pacing each surface to its display's refresh (§10) comes from the renderer's vsync'd presentation and the platform's frame callbacks ([frame design](frame.md) §4).
- `cx.exit()` exits the loop; windows still open are reported through `surface_lost(…, Gone)` before `run` returns, and `run` returns `Ok(())`.
- `targets()` is `TargetKind::Handles`.
- The monitor is read on every resize, scale change, move and frame, because Wayland sends no `Moved` and a move between monitors of equal scale sends no scale change; a display change on its own is still reported. A monitor's `DisplayId` follows the monitor's identity as winit gives it, its `MonitorHandle`: the display's UUID on macOS, the `HMONITOR` on Windows, the RandR CRTC on X11 and the `wl_output` global on Wayland. Rearranging displays doesn't change an id, and monitors connected together always have different ones, two of one model included; a monitor plugged in again may get a new id, and on X11 one plugged in later may take the id of one unplugged from its CRTC. A window on no monitor has an id of its own.
- A closed window is kept until its `surface_lost` has been delivered, and so is every window when winit calls `exiting` as the loop ends, so a renderer is told a surface is gone before the host lets go of its window. A window waiting for its report belongs to the driver, so a handler that panics in `surface_lost` drops it after the handler. `run` lends winit its event loop instead of giving it away, and drops the handler first, so a surface the renderer still holds never outlives the connection to the display server: a winit window on Wayland doesn't keep that connection open. iOS is the exception: winit can't lend the loop there, and UIKit never returns from it. While the loop exits, `open` creates no window and its id is never reported, so a handler that opens a window from `surface_lost` can't keep the loop alive.
- A loss says whether the surface comes back: `Suspended` on suspend, `Gone` when its window is closed, destroyed or never created, or the loop exits. A window closed or destroyed while suspended is reported again, as `Gone`, so a handler never waits for a surface that won't return.
- On Windows, a scale change reports the new scale with the window's old size, and the `Resized` that follows corrects it.
- A window opened during a handler call reports its first `surface_changed` right after that call returns, since the context can't call the handler while it's in a call. A window that couldn't be created reports `surface_lost(…, Gone)` the same way.
- `run` returns `Error::Loop` if winit's loop ends with an error, such as a lost connection to the display server. winit 0.30 calls its `exiting` callback, which reports the surfaces lost, before it returns that error; its API doesn't promise that, so a surface left unreported is dropped with the app when `run` returns.

`translate` handles surface changes, close requests, redraws, window moves and destruction. A scale change reads the new size through the callback `|| window.inner_size()` because `ScaleFactorChanged` carries a size writer. Only winit's loop can build that event, so the smoke example covers it.

For other events, `Input::translate` uses the window's own modifiers, held buttons, cursor position and pending enter. A drag outside after `CursorLeft` produces moves without an enter until `CursorEntered`. The driver checks that the window still exists before it delivers a second event. Tests pass a `KeyParts` to `Input::key` because a private field prevents them from constructing winit's `KeyEvent`.

**Text rule.** A press can produce text only if the key has text. On targets with winit's modifier supplement, the adapter reads that text with all modifiers applied. It drops empty text and text containing control characters. Shift never changes which row applies.

| Row | Held (besides Shift) | Windows | macOS | Linux and other Unix |
|---|---|---|---|---|
| R1 | Meta, with anything else | no text | no text | no text |
| R2 | Control without Alt | no text | no text | no text |
| R3 | Control and Alt | text (left Control+Alt types AltGr characters) | no text | no text |
| R4 | Alt without Control | no text | text (Option types) | no text |
| R5 | none | text | text | text |

Linux reports AltGr with Alt clear, and Windows clears Control and Alt while the AltGr key is held, so AltGr+Q uses R5 on both. On Windows, a left Control+Alt chord produces no text when the layout supplies no modified character.

## 6. Testing

- The `WindowId` → `SurfaceId` map gives distinct ids and maps each back; displays get stable ids, distinct monitors distinct ones, and a window on no monitor one of its own.
- The driver, with a fake loop and windows and a handler that records its calls: each row of the table in §5, the reports a call makes after it returns, and the windows opened while the loop exits.
- Chord tests cover Shift+A on every column, Control+1, Control+=, Control+A, Command+A, Super+A, Alt+A, AltGr+Q, Control+Alt+Q, Control+Alt+A and Option+E.
- Seven `normalize_*` tests cover mouse buttons, motion, both wheel units, modifiers, repeat and text. Layout checks scaling in `normalize_cursor_move_scaled`. The key tests cover the Super and Space renames and round-trip every supported name and code. The driver's `input_reaches_the_app` checks event order across two windows and closes one on enter. Run `cargo run -p artic-examples --example input` to print events from a real window.
- `artic-platform`: `Waker` is `Clone + Send + Sync` and `wake()` runs the host's hook; a minimal fake host drives a recording `AppHandler`, showing a host can be written against the seam alone, as `TestHost` (#101) will be.
- `cargo deny` bans `winit` everywhere but `artic-winit`, and no `winit` type appears in `artic-winit`'s public items outside the hidden `testing` module its benches use.
- A smoke example, `artic-examples/examples/smoke.rs`: an `AppHandler` that opens one window in `started`, through `HostContext::windows()` with a `WindowDesc` it builds itself, and asks for a frame after each frame; with `ARTIC_SMOKE_FRAMES=N` it exits after N frames, otherwise it runs until the window closes. It calls only `Host::new()` and `run`, with no target-specific code, and draws nothing: it checks the host alone, without the runner, and the `frames` example draws through the runner. #53 runs it in CI; the PR records manual runs on Windows, macOS and Linux.

## 7. What this changes

| Before (§10, [backends](backends.md)) | After |
| --- | --- |
| `Host::run(self, app: App)` | `Host::run(self, app: impl AppHandler + 'static) -> Result<(), Self::Error>`; `App` stays the app author's type |
| Capabilities as methods on `Host` | Capabilities on `HostContext`, reached inside callbacks; `Host` keeps `targets()` and `run` |
| "artic asks for frames and wake-ups through a small handle" | `HostContext::request_frame` and `exit` on every call; `Waker` for other threads |
| The host drains the dispatcher | artic drains it in `woken` and after events |
| `PlatformHost` stubs that must not panic (#39's first text) | absent capabilities return `None` |
