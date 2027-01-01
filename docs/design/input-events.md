# Design: input events

Issue: #76. Builds on: raw input (#73), hit testing (#74), routed events (#75), the [element design](element.md), the [host seam](host.md) and the [frame pipeline](frame.md). Unblocks: #77 (pointer capture), #78 (focus), #87 (`Button`), #101 (`TestHost`), #134 (`Popup`), #151 (gestures).

Input arrives from the host as raw events in physical pixels. This document fixes how the runner turns them into routed events on the element that should see them, in which order an element's own reaction and the app's handlers run, and how `PointerEntered` and `PointerExited` follow the pointer. The lifecycle events (`Loaded`, `SizeChanged` and the rest) are the issue's second change, fixed in the [lifecycle events design](lifecycle-events.md); the `Event<A>` fields every element declares are its third (section 8).

## 1. The pieces

| Piece | Crate | What it is |
| --- | --- | --- |
| `PointerPressed`, `KeyDown` and the rest, as `static RoutedEvent<A>` | `artic-element` (`events`) | One descriptor per event, named as the spec writes it. The module's rustdoc lists each with its strategy |
| `PointerEventArgs`, `PointerWheelEventArgs`, `KeyEventArgs`, `TextInputEventArgs`, `RoutedEventArgs` | `artic-element` (`events`) | What a handler receives. The raw `Pointer`, `PointerWheel`, `Key` or `TextInput` is kept whole inside; the two pointer args keep a `PointerLocation` beside the raw event |
| `PointerLocation` | `artic-element` (`events`) | Where a pointer event happened: the surface position and each listed node's position; both pointer args embed it |
| `InputEvent<'a>` | `artic-element` | What `Element::on_event` receives: one variant per input event, each borrowing its args. It replaces the placeholder in `artic-core`, since the args hold layout types |
| `EventCx` | `artic-element` | The element's input context: its node and the event's source |
| `InputRouter` | `artic-element` | Per-surface input state: the hit cache and each pointer's hover. It turns a raw event into routed ones |
| `Runner::event` | `artic-platform` | Finds the surface the event is for and calls its router, then settles as for any event |

Raw input types stay in `artic-core`, so a host adapter builds them without the element crate. Routed input events and their args are in `artic-element`, where `Point` and the routing live.

## 2. The events and their routes

Each input event comes as a pair: a `Preview*` event that tunnels from the surface root to the source, then the event itself that bubbles back. Both phases run over one route, so a handled preview stops the bubbling event ([routed events](../spec/technical_spec.md)). `PointerEntered` and `PointerExited` are direct: bubbling them would tell every ancestor that the pointer had just entered it.

| Event | Strategy | Args | Raised |
| --- | --- | --- | --- |
| `PreviewPointerPressed` | Tunnel | `PointerEventArgs` | a pointer or touch goes down, at the element under it |
| `PointerPressed` | Bubble | `PointerEventArgs` | after its preview |
| `PreviewPointerReleased` | Tunnel | `PointerEventArgs` | a pointer or touch goes up |
| `PointerReleased` | Bubble | `PointerEventArgs` | after its preview |
| `PreviewPointerMoved` | Tunnel | `PointerEventArgs` | a pointer moves |
| `PointerMoved` | Bubble | `PointerEventArgs` | after its preview |
| `PreviewPointerWheel` | Tunnel | `PointerWheelEventArgs` | a wheel turns over an element |
| `PointerWheel` | Bubble | `PointerWheelEventArgs` | after its preview |
| `PreviewKeyDown` | Tunnel | `KeyEventArgs` | a key goes down |
| `KeyDown` | Bubble | `KeyEventArgs` | after its preview |
| `PreviewKeyUp` | Tunnel | `KeyEventArgs` | a key goes up |
| `KeyUp` | Bubble | `KeyEventArgs` | after its preview |
| `PreviewTextInput` | Tunnel | `TextInputEventArgs` | text is entered |
| `TextInput` | Bubble | `TextInputEventArgs` | after its preview |
| `PointerEntered` | Direct | `PointerEventArgs` | the pointer is over an element it wasn't over |
| `PointerExited` | Direct | `PointerEventArgs` | the pointer stops being over an element |
| `GotFocus` | Bubble | `RoutedEventArgs` | an element takes focus (raised by #78) |
| `LostFocus` | Bubble | `RoutedEventArgs` | an element loses focus (raised by #78) |

Focus events bubble, as in WPF, so a container can watch the focus move inside it. They are declared here so every args type and descriptor lives in one module; nothing raises them until #78 adds the focus manager.

`PointerEventArgs` holds the raw `Pointer` (its position in physical pixels, id, kind, buttons and modifiers) and a `PointerLocation`, whose `position` is the point in logical pixels in the coordinates of the surface root's parent. A handler on any node of the route also gets the point in that node's own coordinates through `position_in(node)`, since no handler can compute it: the layout lives in the pipeline, not in the tree. `position_in` is `None` for a node that is not on the event's list, was freed, or is no longer arranged. `PointerWheelEventArgs` holds the raw `PointerWheel` and the same `PointerLocation`; each args type has `position_in` as a shortcut. The event's source is not repeated in the args: `RouteCx::source` and `EventCx::source` give it.

## 3. Class handling

An element reacts to input in two ways: its own built-in behavior, `Element::on_event` (WPF's class handling), and the handlers app code subscribed on its node. At each node of the main phase of the nine input events (`PointerPressed`, `PointerReleased`, `PointerMoved`, `PointerWheel`, `KeyDown`, `KeyUp`, `TextInput`, `PointerEntered` and `PointerExited`), `on_event` runs first, and only while the event is unhandled. The user chose "Control first, only while unhandled (Recommended)" (2026-12-22). A control therefore gets the first say, as WPF's class handlers do, and an app that wants to pre-empt one handles the `Preview*` event, which reaches the node before the control's main phase.

- `on_event` returning `Handled::Yes` skips the node's own handlers and the rest of the route, like any handler's `Yes`. Handlers registered with `subscribe_including_handled` still see the event.
- The route and its handlers are fixed before the first call, as for every routed event. A node that has no handler is still a stop of the route, so its `on_event` runs. A node freed during the raise is skipped.
- The route runs as usual on a disabled element, and only the control's own `on_event` is skipped. The user chose "Yes: only the control's own handler is skipped (Recommended)" (2026-12-22). The element's `IsEnabled` gate that `#[element]` writes around `on_event` is unchanged, and app handlers on a disabled element still see the event.
- A node that is not an element, or is stale, is skipped.

`on_event` holds `&mut self`, borrowed from the tree, so it cannot reach the tree. What a control asks for is a request its `EventCx` records, in order: raise an event (`cx.raise(&CLICK, args)`, which #87's `Button` needs for `Click`), capture the pointer (#77) or move focus (#78). The router applies the requests right after `on_event` returns at that stop, before that stop's app handlers. The user chose "Right after the control's handler, before the node's app handlers (Recommended)" (2026-12-22). So a `Click` raised by a button runs as a nested route with its own snapshot, and its handlers run before the `PointerReleased` handlers at and above the button, as WPF's `Button.OnMouseLeftButtonUp` raises `Click`; focus and capture are in place for the stop's own handlers. The nesting is one level deep by construction: a raised event is no input event, so its route has no class hook and no `on_event` that could record more requests.

This change adds no request: `EventCx` records nothing yet, and #77, #78 and #87 each add their request kind to the shape fixed here.

## 4. Pointer routing and hover

The router converts the raw position to logical pixels with the surface's scale and hit-tests it under the surface root, through the surface's `HitCache`. The target is the element the hit test finds. A position that isn't finite, or a scale that isn't positive and finite, ends a press, a move, an enter, a release of a mouse or pen and a wheel turn without raising anything, and the hover state stays as it was. The events that end a hover are the exception: a `Leave`, a `Cancel` and the `Up` of a touch contact always end it, and raise the exits with the last position of the pointer that was finite, which the hover keeps beside its last raw event, so no handler sees a position that isn't a number. A point on no element has no target, so no pair is raised, and every element the pointer was over is exited.

The router returns only the result of the event's own pair: an enter, a leave and a cancel raise no pair and return `Handled::No`, and a handled `PointerEntered` or `PointerExited` does not make the event handled, since a direct event has no route left to stop and its `Handled::Yes` already skipped the node's own handlers. The return lets a host pass unhandled input on; no host reads it yet.

The router keeps one hover entry per `PointerId`: the pointer's last raw event, its last finite position and the chain of nodes from the surface root to its target. A mouse and each finger hover apart.

Order within one event, as the W3C Pointer Events order has it:

| Phase | What the router does |
| --- | --- |
| `Enter` | updates hover only |
| `Down`, `Move` | updates hover (exits, then enters), then raises the pair (pressed, moved) |
| `Up` of a mouse or pen | updates hover as a move does, then raises the released pair |
| `Up` of a touch contact | raises the released pair, then exits the contact's whole chain and forgets it, since a finger that lifts is no longer over anything. At a position that isn't finite there is no target and no pair, and the chain is still exited |
| `Leave`, `Cancel` | exits the whole chain and forgets the pointer, whatever position or scale it comes with |

A `Leave` or `Cancel` for a pointer the router never saw does nothing. A `Down` with no earlier `Enter`, as a touch gives, starts hover there.

**Hover diff.** The new target's chain is compared with the old chain by common prefix, so every element whose "pointer is over" state changes gets an event, and not only the deepest. The user chose "Compare whole ancestor chains (Recommended)" (2026-12-22). `PointerExited` is raised on each old node past the common prefix, deepest first, then `PointerEntered` on each new node past it, outermost first. Their args carry the pointer that caused them and positions for the union of both chains, so `position_in(cx.source())` is `Some` on every raise; a node freed or no longer arranged gets `None`, and a node moved under another parent that is still under the pointer reads its position in its coordinates as it is arranged now. A node moved under another parent between two events is exited and entered again, which follows from comparing chains.

**Positions.** The args carry a `PointerLocation`: the position in the surface root's parent and a position in each listed node's own coordinates. The user chose "Surface position plus a position for every route node (Recommended)" (2026-12-22). The router computes them by walking the chain from the surface root down, applying the same inverse placement the hit walk does, and stops at a node that was freed, is unarranged or is no longer a visual child of the previous node.

**Refresh.** Content can move under a pointer that does not. After each drawn frame, before the `after_present` hooks run, the router converts each hovering pointer's stored physical position with the surface's current scale, so a scale change counts, hit-tests again and raises the same diff, with the stored raw event as the args. The user chose "Re-check after each drawn frame (Recommended)" (2026-12-22). The args are the last event's data: no device event caused the diff, which the rustdoc says. The hit cache answers an unchanged tree from its key. A hook's write is checked after the frame that draws it, since the hit test reads layers and hit-test visibility live and must see the tree as it was drawn.

**The wheel** takes the same path without hover changes, and only its position decides the target. Its delta reaches handlers as the host sent it. Its location is built on the same path and carries a position in each node from the surface root to the target, as a press's does, so a handler that zooms at the cursor reads its point in its own coordinates.

## 5. Keys and text

Until focus exists (#78) the target of a key or text event is the surface root. `PreviewKeyDown` tunnels from the application down to the root, then `KeyDown` bubbles back up; a key goes to the pair by its state (`Up` raises `KeyUp`). No layout is needed, so keys route before the first frame. Every key value the host reports is raised as sent, repeats included, and so is empty text. An app that wants every key before the surface handles `PreviewKeyDown` on an ancestor: a `Handled::Yes` there stops `KeyDown` on the target, and neither the root's handlers nor its `on_event` run.

## 6. The runner

`Runner::event` finds the surface the event names and, for the four input variants, calls that surface's `InputRouter` with the tree, the pipeline's `ElementNodes` (the pipeline owns the layout manager the surface was laid out with) and the surface's root. Pointer and wheel events need the surface's `SurfaceInfo` for the scale. An unknown id, a spare or suspended surface, or a pointer or wheel event before the surface has a `SurfaceInfo` is dropped. The runner then settles as it does for every event, so a handler's write asks for a frame in the same call. The router lives in the surface's `Bound`. Every removal of the surface's state ends its hovers first (`InputRouter::end_hovers`: the user chose "End every hover on any surface loss (Recommended)", 2026-12-23, and "Yes: every removal ends its hovers (Recommended)", 2026-12-23): a loss, suspended or gone, since artic-winit forwards input while a surface is suspended and no host says where its pointers are after a loss, and the runner no longer showing the surface, because it was closed or taken out of the `Application`. A surface that goes is only queued where the runner decides it goes (`reconcile`); its exits run in the settle loop, which then drains, lists the surfaces and reconciles again until a pass ended no router that held a hover (the user chose "Redesign: exits run in the settle loop (Recommended)", 2026-12-23). So app code in an exit handler runs where the loop's invariants hold: a write it makes, through an effect too, marks the surfaces that stay in the same call, and a window it closes or frees goes in the same settle, on a later pass. The loop goes round while a pass raised anything, at most 64 passes ([lifecycle events](lifecycle-events.md) section 4). A gone or removed surface's router goes with its `Bound`, after the exits. A suspended loss only marks the surface and queues its hovers to end: they end in the first pass of the settle, with every other surface that stopped taking input, which is where the invariants hold too. Handlers cannot reach the router, which the runner borrows for the call, so no input is routed re-entrantly.

## 7. Testing

| Crate | Tests |
| --- | --- |
| `artic-element` | `the_table_lists_every_event_with_its_route` (the module's rustdoc table against each descriptor's name and strategy), `event_cx_hands_back_its_node_and_source`; the routing tests of `tests/input.rs`: `pointer_pressed_reaches_hit_target`, `preview_pointer_pressed_tunnels_first`, `on_event_runs_before_the_handlers_at_its_node`, `a_handled_event_skips_on_event_further_up`, `a_disabled_element_keeps_its_handlers_but_not_on_event`, `positions_are_in_each_nodes_own_coordinates`, `a_non_finite_position_routes_nothing`, `pointer_entered_exited_on_move`, `key_down_routes_to_root_without_focus`, `preview_key_down_handled_on_the_root_stops_key_down_on_the_target`, `refresh_exits_an_element_that_moved_away` |
| `artic-platform`, through `Runner` and the fake host | `a_pointer_press_reaches_the_element_under_it`, `a_key_reaches_the_surface_root_before_any_frame`, `input_for_an_unknown_or_suspended_surface_is_dropped`, `a_handler_write_asks_for_a_frame` |

Benchmarks time the router's paths (a press at depth 1, 8 and 32, a move that keeps or changes its target, a refresh, the wheel, a key and text) and the runner's `event` and drawn-frame paths, and the paths that end a hover: ending every hover, a leave, and a surface loss or a closed window with a hovering pointer (`settle/surface_lost_hovering`, `settle/close_hovering`).

## 8. Pull requests

| PR | Contents | Done when |
| --- | --- | --- |
| A | this document; the descriptors and args, `InputEvent`, class handling, pointer, hover, key and text routing, the runner wiring and the benchmarks; spec sections 7, 9 and 12, `element.md`, `host.md` and `frame.md` | the tests in section 7 |
| B (done) | `AttachedToVisualTree`, `DetachedFromVisualTree`, `Loaded`, `Unloaded`, `SizeChanged` and `SizeChangedEventArgs`, with a visual link log in the tree and a lifecycle pass; its decisions are in the [lifecycle events design](lifecycle-events.md) | `loaded_raised_once_after_first_layout`, `unloaded_on_detach`, `size_changed_after_arrange_change` |
| C | the `Event<A>` fields every element declares, so a UI language finds them by name, and the registry test that an `EventInfo` exists for each; its decision is where the fields live | the registry test |

C shares `events.rs`, this section and the spec's core events line with B, so C is its own unit and lands after B.

## 9. What this changes

- Spec section 7: `InputEvent` is the routed input event, in `artic-element`.
- Spec section 9: the core events list each event's strategy, and class handling runs before a node's handlers.
- Spec section 12: hover follows the whole chain of ancestors, per pointer.
- `element.md`: `InputEvent` moves out of `artic-core`, and `on_event` runs first at a node.
- `architecture.md`: raw input types live in `artic-core`, routed input events and their args in `artic-element`.
- `host.md` and `frame.md`: what the runner does with each input event.
