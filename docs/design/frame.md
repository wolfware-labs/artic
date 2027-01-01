# Design: the frame pipeline

Issue: #40. Builds on: the [host seam](host.md) (#39), dirty flags (#15), the `Dispatcher` (#16), the retained scene and `Renderer` (#33), `LayoutManager` (#41), `Element` and its property groups ([element design](element.md), #42). Unblocks: #54 (accesskit), #55 (`artic` facade), #110 (style pass), #115 (`Transitions`), #165 (debug overlay).

A **frame** turns changed state into pixels on one surface: posted work runs, the style pass applies, layout measures and arranges what changed, the scene is rebuilt from the nodes that need it, and the renderer draws it. A frame with nothing to do does no work at all, and an app with nothing to do sleeps until the OS or another thread wakes it.

## 1. Who sees what

| Who | Writes | Sees |
| --- | --- | --- |
| The facade ([facade design](facade.md), #55) | builds the tree from the views, then `Runner::new(tree, renderer, engine, application)` with the engine it creates, `artic_text::Engine::system()` ([surface design](surface.md), [text design](text.md)) and `artic_platform::run(host, runner)` | `Runner`, `run`, `Hooks`, `Error` |
| Features that run inside a frame (style pass, size classes, transitions) | a closure registered on `Hooks` | `Hooks`, `UiTree`, `SurfaceInfo`, `FrameStats` |
| Tests and the debug overlay (#165) | | `FrameStats`, per frame and per surface |
| Host adapters | nothing new | `Runner` is an ordinary `AppHandler` |

## 2. Layers

All in `artic-platform`, which depends on `artic-element` to drive the tree as `dyn Element`. It still names no concrete control and no style or theme crate.

| Type | Role |
| --- | --- |
| `Pipeline` | One surface, no host: `prepare` runs layout, the accessibility pass ([accessibility design](accessibility.md), #54) and composition for the surface's root and returns a `Frame`; it is `layout` followed by `compose`, which the runner calls apart to raise `Loaded` and `SizeChanged` between them, and a frame that lays out more than once reports the sum of its layouts; `present` hands it to the renderer. Owns the surface's `LayoutManager`, `Compositor` and `AccessTree`, and the last `Scene` it presented |
| `Frame` | The surface's `SurfaceId`, size and scale, the owned `Scene`, the host's `Clock` and the stats so far. `Send` |
| `FrameStats` | `{ measured: u32, arranged: u32, recorded: u32, rendered: bool, times: StageTimes }`, `Copy + Eq + Default` |
| `Hooks` | Lists of boxed closures: per frame stage `before_layout`, `after_present`, `wants_frame`, and `on_error` for each error the runner reports, a frame that failed or a loop of lifecycle events that did not settle; and `after_drain`, which every host call runs when it settles |
| `Runner<R: Renderer>` | `impl AppHandler`. Owns the `UiTree`, the renderer, the text engine, the `Hooks` and the `ElementTypes` cast table, built once and lent with the engine to every pipeline as `FrameServices`, and per surface its root, latest `SurfaceInfo`, a `needs_frame` mark, and its `Pipeline` |
| `run(host, runner) -> Result<(), Error>` | Checks `renderer.accepts(host.targets())`, then `host.run(runner)`; returns the first error a frame failed with, if any, or else the host's own error, when the host's `run` returns |
| `Error` | `#[non_exhaustive]`: `Unsupported(TargetKind)`: the renderer can't draw on what the host offers; `Render(RenderError)`: a frame failed; `Host(Box<dyn Error + Send + Sync>)`: the host's loop failed; `Unsettled { passes }`: lifecycle handlers kept changing the tree for that many passes, a report that is no failure |

```rust,ignore
impl<R: Renderer> Runner<R> {
    pub fn new(tree: UiTree, renderer: R, text: Box<dyn TextEngine>, application: NodeId) -> Self;
    pub fn hooks(&mut self) -> &mut Hooks;
}

impl Hooks {
    pub fn before_layout(
        &mut self,
        hook: impl FnMut(&mut UiTree, NodeId, &SurfaceInfo, Duration) + 'static,
    );
    pub fn after_present(&mut self, hook: impl FnMut(&UiTree, NodeId, &FrameStats) + 'static);
    pub fn wants_frame(&mut self, hook: impl FnMut() -> bool + 'static);
    pub fn on_error(&mut self, hook: impl FnMut(&Error) + 'static);
    pub fn after_drain(&mut self, hook: impl FnMut(&mut UiTree) + 'static);
}
```

The runner owns the tree and lends it to each stage and hook in turn, so the tree, a surface's pipeline and the renderer are borrowed as separate fields, never as one struct, and no hook needs a `RefCell` to reach the tree.

Hooks are stages of a frame, with one exception: `after_drain` runs at the end of every host call, after its drain, so work another thread posted can reach the tree there, as view hot reload (#63) does: its watcher thread sends the changed files to the service and posts a task that only wakes the loop, and its after-drain hook takes them and loads each. Features that react to host events, such as the OS color scheme (#118), safe-area and keyboard insets (#147, #150) and platform defaults (#152, #156), arrive with their `HostEvent` variants and their own handlers.

Each surface has a pipeline of its own because each cache is cleaned per root: `LayoutManager::run` drops what it knew about nodes outside the root it lays out, and `Compositor::compose` drops the fragments it didn't visit, so two windows sharing one would discard each other's work on every frame.

Surface roots are disjoint: each `Surface` is a child of the `Application` and a `Surface` is accepted nowhere else ([surface design](surface.md) §2), and a node has one visual parent, so it belongs to at most one surface. Each pipeline therefore clears layout and render flags only on its own surface's nodes, and one surface's frame never consumes another's invalidation.

## 3. From a write to a request

A property write records that work exists and calls nothing: the `HostContext` that can ask for a frame exists only during an `AppHandler` call, and running code in the middle of a write invites re-entrancy.

`artic-core` keeps one **pending** flag per `UiTree`. Each property a node lists has a sink: a mark its signal calls in the write that changes the property's effective value, or the value of a source it inherits from, which sets the node's dirty cell and that flag through a dirty handle. Every path that marks a node dirty sets both: a property write, `UiTree::mark_dirty`, and a child added to or removed from the visual tree. A node drawn by its logical parent (`UiTree::set_drawn_by_parent`), such as an inline run, keeps no flags while it has a parent: its handle marks the parent instead, up to the first ancestor that draws on its own, and joining or leaving a parent marks that parent for layout and rendering. `UiTree::take_pending()` returns the flag and clears it. A mark that adds `Affects::LAYOUT`, `Affects::PARENT_LAYOUT` or `Affects::PARENT_ARRANGE` to a node queues the node for that stage. `UiTree::take_dirty` hands each surface's `LayoutManager` the queued nodes under its root, so layout finds what changed without walking the tree. A queued node that every surface found outside its root, such as one in a cached page or a subtree not yet attached, leaves the queue until the structure changes or a new surface asks, so frames stop paying for it; links made under no surface's root are set aside the same way. Layout walks a surface's subtree only after `UiTree::take_relinked` says a visual link under its root was made or cut.

After drawing requested frames, the host calls `idle` before sleeping. The runner drains foreground work and runs at most one background job. Then it settles, so a background write can request a frame. It checks the background queue again after settling because a hook or task can add work during either drain. As long as jobs remain, the host gets an immediate wake time and can draw frames between jobs.

The runner ends every `AppHandler` call by **settling**, a loop of passes, each of the steps below. App code runs in the last step of a pass, so the loop goes round again, to drain what it did, while a pass raised anything (an exit or a lifecycle event), and ends when none did, or after `PASSES` (64) passes: a settle that reaches the cap reports `Error::Unsettled` once, requests no frame and posts no wake, so what is left raises at the next host call ([lifecycle events design](lifecycle-events.md) section 4). The `after_drain` hooks run in the first pass only.

1. **Drain** the foreground queues. The runner calls `Dispatcher::run_pending()` and then `flush_effects()` until those queues are empty. The dispatcher flushes effects after each task. The extra flush handles writes made directly in a callback or hook, even with no task queued. An effect can post another task. After the first drain the runner calls the `after_drain` hooks with the tree, then drains again so their writes and tasks settle in the same call.
2. If `tree.take_pending()` is true, every live surface gets `needs_frame` and a `cx.request_frame`.
3. **Reconcile**: when `UiTree::structure_generation()` moved since the last check, the runner first checks the `Application`'s shape (only `Surface` children, each a visual child of it, none inside another) and lists its surfaces again; then the host is made to match those surfaces, opening, updating and closing them ([surface design](surface.md) §4; opening and updating a window that sizes to its content applies the templates under it before measuring), so an `IsOpen` or `Desktop` write from any call reaches the host in the same settle. A surface it stops showing, closed or out of the `Application`, is taken out of the bound list and queued with its router.
4. **End the exits** of the queued surfaces and of every surface suspended since the last pass: each router raises `PointerExited` for each pointer that was over an element, deepest first, and a surface that went is dropped. A window an exit handler closes or frees, or a write it makes, is caught by the next pass.
5. **Raise the structural lifecycle events**: `Lifecycle::structural` reads the tree's visual link log and raises `DetachedFromVisualTree`, `Unloaded` and `AttachedToVisualTree` for the nodes that left or joined the `Application`'s tree since the last pass. A handler's own links are picked up by the next pass.

Every change happens inside some call (an event, a wake-up, a task run from one), so settling catches it. The flag is tree-wide, so a change in one window also redraws the others: each one composes again and presents, but records nothing that didn't change. A flag per surface would avoid that and can replace this one behind `take_pending`.

Only writes set the pending flag. The runner never requests a frame just because a node still has dirty flags. A hidden subtree keeps its render flags (element design §7) without asking for frames.

## 4. One frame

`AppHandler::frame(cx, surface, target, time)`:

1. If the surface is unknown or lost, or has no `SurfaceInfo` yet, settle (section 3) and return. Every way out of a frame ends in a settle, so the `after_drain` hooks run at the end of each frame call.
2. Drain, then run the `before_layout` hooks with this surface's root, `SurfaceInfo` and the frame's `time`, the host's monotonic estimate of when the frame reaches the display, so animations tick from the display's timing rather than a clock of their own. After the hooks, run the [template pass](templates.md) under the surface root.
3. Drain again, so the effects of writes by hooks and templates land, then `take_pending()`; if true, mark every surface and request frames for the others. Writes from step 2, such as the style pass's, count for this frame. If the hooks changed the tree's structure, the `Application`'s shape is checked again here, so a hook that breaks it is caught before anything renders. If the surface is now closed or out of the `Application`, the runner settles and returns. When this surface is marked, the runner then runs the **lifecycle rounds** of [lifecycle events](lifecycle-events.md) section 4: each lays the surface out and raises `Loaded` and `SizeChanged` for that layout; when that raised anything, the runner drains, repeats this step's guard and applies templates, and lays out again if the handlers changed the tree, for at most `FRAME_ROUNDS` (8) layouts.
4. If this surface isn't marked, nothing changed for it, but the host still asked for pixels: an OS redraw, such as a window uncovered or restored, reaches `frame` like a requested one, and a host can't always tell them apart (winit can't). The pipeline presents the last `Scene` again, with nothing measured or recorded; the `after_present` hooks and `wants_frame` run as in step 6, then the runner settles and the loop goes back to sleep. A surface with no scene yet has nothing to present again, so the frame only settles.
5. Clear the mark and run the pipeline's stages, lending the runner's `ElementTypes`, text engine and the host's `accessibility` capability, if it has one, as `FrameServices`, from which the pipeline builds the `LayoutNodes` and render `Nodes` for this frame. `Pipeline::layout` is the first stage and `Pipeline::compose` the rest; `prepare` is the two in a row, and the rounds of step 3 call `layout` once for each round, so a frame's stats sum their `measured`, `arranged` and layout time:
   - `LayoutManager::run` at `size / scale` in logical units, with pixel snapping and the runner's text engine ([text design](text.md)). It measures only layout-dirty nodes and those whose desired size a change reached, and reports the nodes whose arranged size changed and the nodes whose layout result was set or dropped, including by a `measure` call since the last run.
   - The accessibility pass, while a screen reader reads the surface ([accessibility design](accessibility.md) section 4). It reads the render flags, the pipeline's stale set and layout's rectangles and clears nothing.
   - `Compositor::compose` through the pipeline's render `Nodes` (section 5). It records only render-dirty nodes and the nodes layout resized or changed the layout result of, and reuses every other fragment.
6. `pipeline.present(renderer, frame, target)` builds the renderer's `SurfaceView` from the frame's id, size and scale and the lent target, and renders. After a frame drew, the surface's `InputRouter` checks again what each hovering pointer is over, at the surface's scale, since layout may have moved content under a pointer that didn't move (`refresh`, [input events design](input-events.md) section 4); it raises `PointerExited` and `PointerEntered` for a change, whose handlers' writes settle in step 8. Then the `after_present` hooks run with the stats, so the refresh sees the tree as it was drawn and a hook's write is checked after the frame that draws it.
7. If any `wants_frame` hook returns true, mark the surface and request its next frame.
8. Settle (section 3). A write made in steps 5 to 7, such as by an `after_present` hook, sets the pending flag after step 3 read it; settling marks the surfaces and asks for exactly one more frame.

Each stage clears a node's flag before doing the node's work, never after: `LayoutManager::run` already clears `LAYOUT` before it measures, and the compositor clears `RENDER` before it calls `record`. A write made during that work, such as from an element's `render`, then sets the flag again and survives to the follow-up frame instead of being cleared with the work it came too late for.

Layout reports resized nodes rather than marking them render-dirty: a mark would set the pending flag in the middle of the frame and cost a second, empty frame after every layout change, such as each step of a window resize. The lifecycle handlers of step 3's rounds are the one app code that runs between layout and composition and may write: a write sets the pending flag, which the round reads, so it is drawn in this frame, and the drawn surface keeps its `needs_frame` as it was.

Pacing comes from the host and the renderer: a surface asks for its next frame only from step 7, and a renderer that presents in step with the display (as `artic-vello` does) holds that request to the display's refresh, so each surface runs at its own display's rate.

### The scene boundary

v1 renders on the UI thread, but a render thread must stay possible without changing the API (D6, spec §11). What makes it possible is data that moves by value: `prepare` reads the tree, `present` reads only the `Frame`, which owns its `Scene` and is `Send`. A test asserts `Frame: Send`, so the boundary can't silently break. The scene is half of what a render thread needs; the other half is a target it can keep. `present` takes the `Target` the host lends for one `frame` call, and its `Handles`, `Pixels` and `Custom` variants all borrow from the host, so a render thread also needs the host to hand the renderer a presentation target it owns, such as the window's raw handles kept for the window's lifetime. That is the render thread's own change, at the host seam, and it leaves `prepare`, `Frame` and the tree side of the pipeline as they are.

## 5. The render `Nodes`

The compositor's `Nodes` for any laid-out `dyn Element` is `artic_element::ElementNodes`, which finds each node's element through `ElementTypes`; the pipeline wraps it to add `stale`, and `artic_test`'s `Headless::record` uses it to draw one node the same way:

- `layers(tree, node)` casts the node and calls `Element::layers` with its arranged size from `LayoutManager::rect`. The element's own transform pivots on its center in its own coordinates, so the node's layout offset is composed after it: `transform.then(translate(rect.origin))`, or the offset alone when the element has none. `LayoutManager::rect` is in the parent's coordinates, and the compositor nests children inside their parent's layers, so offsets add up down the tree.
- `record(tree, node, builder)` casts the node and calls `Element::render` with a `RenderCx` for it, which carries the node's arranged size (`RenderCx::size`) and its layout result (`RenderCx::layout_result`, such as a shaped paragraph), so an element draws to the box layout gave it, with what layout worked out.
- `stale(node)` is true for the nodes layout resized or changed the layout result of, and the compositor hasn't recorded since. The pipeline keeps them in a set that layout's `resized` and `results` add to and recording removes from, and drops entries for nodes that left the root's subtree, so a node resized while hidden, which the compositor skips, is still recorded again when it's shown. The compositor re-records a node that is render-dirty, stale, or has no fragment yet, so a node whose box changed without any property changing doesn't keep a drawing of the old size. A node that only moved stays as recorded: its offset is a layer.

A node that isn't an element gets default layers and records nothing. A node layout never arranged isn't drawn.

## 6. Surfaces and events

| Call | The runner |
| --- | --- |
| `started` | hands the host's `Waker` to its `WakeClaim`, the dispatcher's wake hook (`Dispatcher::set_wake`) claimed for this thread, which can't be sent to another, so a `Dispatcher::post` from another thread wakes the loop and its task runs on this thread, and holds the claim until the runner drops, which removes the hook (tasks posted after that wait for the next runner). The claim is the one `hold_wake` gave it, taken before its app was built as `artic::run` does, or else one the runner takes then (`WakeClaim::take`). `run` claims the hook for a runner that holds none before the host starts, and returns `Error::WakeTaken` without starting the host while another runner's hook lives, on any thread. A host started without `run` that finds the hook taken at `started` gets a runner that settles nothing, passes `Error::WakeTaken` to every `on_error` hook and calls `cx.exit()`, as on a fatal render error. Otherwise it sets the dispatcher's clock from `cx.clock()` before settling, so the first reconcile opens each open `Surface` through `cx.windows()` and binds its `SurfaceId` to it ([surface design](surface.md) §4). A host without `Windows`, such as a framebuffer, gets the open surfaces bound in tree order to the surfaces `surface_changed` reports |
| `surface_changed` | keeps the new `SurfaceInfo`, marks the surface and requests a frame for it, even when nothing differs from the last report: a surface reported again after `surface_lost`, such as on resume, has lost what the renderer kept for it and must be drawn again. It marks no node layout-dirty: a size change measures the root again because its logical size changed, and a scale change arranges the surface again from its root, snapped to the new device-pixel grid; measures answer from their caches unless the logical size (device size over scale) changed too, which measures the root again like any resize ([surface design](surface.md) §5) |
| `surface_lost` | calls `renderer.surface_lost`. The surface's router first raises `PointerExited` for every hovering pointer and forgets it, on either loss. A `Suspended` loss then flags the surface lost and keeps its root, since a resume reports it again; a `Gone` loss forgets it, and when no window but closing ones is left, the runner exits |
| `event(CloseRequested)` | closes the window and flags the surface closing, so it gets no more frames; the `Gone` loss the host reports after a close releases the renderer's resources and forgets it. The last window closing exits |
| `event(Pointer)`, `event(PointerWheel)` | the surface's `InputRouter` hit-tests the position at the surface's scale and raises the pointer's routed events on the element under it, with hover's `PointerEntered` and `PointerExited` ([input events design](input-events.md) section 4), then settles. Dropped for an unknown or suspended surface, or one with no `SurfaceInfo` yet |
| `event(Key)`, `event(TextInput)` | the router raises the key or text events on the surface root (section 5 of the input events design), then settles. They need no `SurfaceInfo`, so they route before the first frame; dropped for an unknown or suspended surface |
| `event(Suspended)`, `event(Resumed)` | nothing beyond settling; the surfaces come and go through `surface_lost` and `surface_changed` |
| `event(AccessibilityRequested)` | marks the surface and requests a frame for it, and tells its pipeline that the next accessibility update is full ([accessibility design](accessibility.md) §5) |
| `woken` | settles, running posted tasks and waking due timers |
| `idle` | runs foreground work and up to one background job, settles, then returns the next wake time (§3) |

`AppHandler` calls can't return errors. On `RenderError::SurfaceLost` the runner calls `renderer.surface_lost(id)`, which drops what the renderer kept for the surface (`artic-vello`'s swapchain), then marks the surface and asks for a frame, so the next one rebuilds it. On `RenderError::SurfaceTooLarge`, a surface longer on a side than the renderer can draw (`artic-vello` asks the GPU for its own texture limit rather than wgpu's default of 8192), the runner skips the frame and keeps running: the `on_error` hooks hear of it once, and again only after a frame of that surface has succeeded, so a window dragged back to a size that fits draws again. A frame with no pixels, as in a minimized window, succeeds too, so a too-large window that is minimized and restored is reported again. While a surface is too large, the `wants_frame` hooks ask for no frame for it: a frame skipped at once has no vsync to wait on, so a hook that wants one every frame would spin the loop. A change of the surface's size or content still asks for a frame. Any other render error is passed to every `on_error` hook, and the runner calls `cx.exit()`. `Host::run` returns the host's own error, such as a lost connection to the display server, so `run` hands the host a small private handler around the runner that passes every call on and keeps the first frame error. When the host's `run` returns, `run` returns that error as `Error::Render`, or else the host's error as `Error::Host`, or `Ok(())`: the frame's error wins because it ended the loop. A refused start never reaches that handler, since `run` claims the wake hook before the host starts. A host whose `run` returns at once, such as a browser's, returns `Ok(())`, so `on_error` is how an app on it learns of a failure. A launcher that wraps the runner in its own handler and calls `Host::run` itself, as the `frames` example does, gets the host's error from it and frame errors through `on_error`.

## 7. Stats

Each stage counts what it did: `LayoutManager::run` returns `LayoutStats { measured, arranged, resized, results }`, where `resized` lists the nodes whose arranged size changed, each as `Resized { node, previous, size }`, and `results` the nodes whose layout result was set or dropped since the last run ([text design](text.md)), the compositor counts the fragments it recorded, and `present` sets `rendered`. A frame that stops at step 4 has `FrameStats { rendered: true, ..Default::default() }`, and nothing else ran. Tests and the debug overlay read the stats for that frame through `after_present`.

At startup the runner takes the clock from `HostContext::clock`. The dispatcher uses it for timers, the pipeline for stage times and the renderer for the swapchain wait. `StageTimes` reports the durations of layout, scene composition (`record`) and rendering. The accessibility pass falls between the first two measurements. The pipeline subtracts the renderer's wait for its target from `render`, down to a minimum of zero. A redraw reports zero for all three stages. A pipeline run with `Clock::frozen()` also reports zero.

## 8. Testing

| Crate | Tests |
| --- | --- |
| `artic-core` | `property_write_sets_pending`, `mark_dirty_sets_pending`, `child_change_sets_pending` (taking the pending set resets it, checked in `property_write_sets_pending`) |
| `artic-layout` | `run_reports_measured_and_arranged`: a second run with nothing dirty reports zero; `run_reports_resized`: a node whose size changed is listed, one that only moved isn't; the `results` tests are in the [text design](text.md) |
| `artic-render` | `compose_reports_recorded`: only render-dirty nodes count; `stale_node_is_recorded_again`; `write_during_record_stays_dirty` |
| `artic-platform` | `layout_offset_applies_after_render_transform`, `render_cx_has_the_arranged_size`, and `Frame: Send` as a static assertion |
| `artic-platform`, through `Runner`, a fake `HostContext` and a counting renderer on a `Pixels` target | `clean_frame_is_skipped` (an unasked-for frame measures and records nothing, presents the last scene, and requests no frame, so the loop sleeps), `os_redraw_presents_the_last_scene`, `render_only_change_skips_layout`, `layout_change_remeasures_subtree`, `resize_invalidates_root`, `resized_node_is_recorded_again`, `replaced_result_is_recorded_again`, `node_resized_while_hidden_is_recorded_when_shown`, `windows_keep_their_own_caches`, `write_after_present_requests_one_frame`, `surface_lost_render_error_resets_the_renderer`, `too_large_surface_is_reported_once_and_keeps_running`, `too_large_surface_asks_for_no_frame_until_resized`, `style_write_lands_in_same_frame`, `hook_write_effects_land_in_same_frame`, `wants_frame_requests_another`, `last_surface_closing_exits`, `closed_window_is_released_from_the_renderer`, `render_error_is_returned_from_run`, `render_error_reaches_on_error`, `mismatched_renderer_is_rejected`, `first_render_error_is_returned`, `lost_surface_isnt_returned_from_run`, `render_error_comes_before_the_host_error`, `host_error_is_returned_from_run`, `run_that_draws_returns_ok`, `run_passes_every_host_call_to_the_runner`, `host_that_returns_at_once_runs_ok` |

An `artic-winit` example, `frames`, opens a window with one element through `Runner` and `artic_vello::Renderer`, changes a property once, and exits with an error if any frame runs in the last 500 ms of a 1.5 s run. The Windows and macOS CI jobs run it next to `smoke`. A quiet window, not a frame count, is what it asserts, so a transient resize at startup can't fail it.

## 9. Pull requests

| PR | Contents | Done when |
| --- | --- | --- |
| A | this document; pointers in the element and host designs | approved |
| B | `DirtyHandle`, the pending flag and `take_pending` in `artic-core`; `LayoutStats`; `Nodes::stale`, the compositor's recorded count, and the compositor clearing `RENDER` before `record` | the core, layout and render tests in section 8 |
| C | `Pipeline`, `Frame`, `FrameStats`, `Hooks`, `Runner`, `run`, `Error`, the render `Nodes`, `RenderCx::size`; the `frames` example and its CI step | the `artic-platform` tests in section 8, and `frames` passing on Windows and macOS |
