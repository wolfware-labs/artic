# Design: lifecycle events

Issue: #76 (PR B). Builds on: [input events](input-events.md) (PR A), routed events (#75), the [frame pipeline](frame.md) and the [host seam](host.md). Unblocks: #77 (pointer capture), #78 (focus), #101 (`TestHost`).

Five events report where an element is in its life: `AttachedToVisualTree`, `DetachedFromVisualTree`, `Loaded`, `Unloaded` and `SizeChanged`. All five are direct: they visit the one element and run its handlers, with no route and no class handling. This document fixes what each one means, the order they run in, and when the runner raises them.

## 1. The pieces

| Piece | Crate | What it is |
| --- | --- | --- |
| `AttachedToVisualTree`, `DetachedFromVisualTree`, `Loaded`, `Unloaded`, `SizeChanged`, as `static RoutedEvent<A>` | `artic-element` (`events`) | One descriptor per event; the module's rustdoc lists each with its strategy |
| `SizeChangedEventArgs` | `artic-element` (`events`) | The size before and after, both logical; the four other events carry `RoutedEventArgs` |
| The visual link log | `artic-core` (`UiTree`) | The children whose visual parent changed since the last `take_visual_links`, one entry per node |
| `Resized` | `artic-layout` | One entry of `LayoutStats::resized`: the node, its previous size and its new size |
| `Lifecycle` | `artic-element` | The state of one tree: the attached set, the loaded set and the nodes waiting for their `Loaded`. It reads the log and layout's report and raises the events |
| `Pipeline::layout` and `Pipeline::compose` | `artic-platform` | `prepare` split in two, so the runner can raise `Loaded` and `SizeChanged` between layout and composition |

## 2. What each event means

- **Attached means under the root.** A node is attached when it is a visual descendant of the `Lifecycle`'s root, which for a runner is the `Application`. The root itself is never attached or detached. A surface that is closed but still in the `Application` stays attached and loaded, as a hidden window does; taking it out of the `Application` detaches it.
- `AttachedToVisualTree` and `DetachedFromVisualTree` report a node that joined or left the root's visual tree, once for each node of the subtree that moved.
- `Loaded` follows the first layout of an attached node: the node has a size when its handlers run. It is raised once for each time a node is attached, so a node that leaves and returns is loaded again.
- `Unloaded` follows `DetachedFromVisualTree` for a node that was loaded.
- `SizeChanged` reports a loaded node whose arranged size changed. The first size a node is given is the one `Loaded` follows, so it raises no `SizeChanged`. Handlers cannot read layout, so the args carry both sizes.

Events report net changes since the last pass. A node moved inside the attached tree, detached and attached again before a pass, or attached and detached before a pass, raises nothing, and a move between two surfaces keeps the node loaded.

## 3. The link log and the pass

`UiTree` records, in `attach` and `unlink_unchecked`, each child whose visual parent changed in a `NodeMap<()>`: one entry per node, so a child linked many times is listed once. `take_visual_links` returns the entries still alive and clears the log. The order of the log says nothing, since a subtree built off the tree logs its descendants before its root.

`Lifecycle::structural` works in three steps:

1. **Changed nodes.** A logged node changed when "within the root now" differs from "in the attached set".
2. **Tops.** The tops are the logged changed nodes with no changed logged node of the same kind above them. The highest node of a changed run was linked or cut itself, so it is always logged while `Lifecycle` is the tree's only reader of the log, and its subtree holds every node under it that changed. The order of the log never reaches the result.
3. **Lists.** One reverse pre-order list over the leaving tops' subtrees keeps the nodes in the attached set; one pre-order list over the joining tops' subtrees keeps the nodes not in it.

It then raises every `DetachedFromVisualTree` of the pass, deepest first, every `Unloaded` of the loaded nodes among them in the same order, and every `AttachedToVisualTree`, outermost first. Deepest first for leaving and outermost first for joining follow the hover exits and enters of [input events](input-events.md) section 4. The sets change when the lists are built and the lists are raised after, so handlers see a fixed list. A handler's own links are logged and picked up by the next pass.

`Lifecycle::laid_out` runs after a layout of one surface root: `structural`, then `Loaded` once on each pending node under that root, outermost first by depth, when layout has a rectangle for the root, then `SizeChanged` for each loaded node of the run's `resized` list, in the order layout lists them.

Nodes that wait for their first layout sit in a list for each surface, the child of the root they are under: a node joins the list of its surface when it attaches, and a later pass that sees it moved to another surface moves it, with the waiting nodes below it. A layout looks at the list of its own surface only, so a hidden surface's waiting nodes cost the frames of the others nothing.

## 4. When they run

The structural events run in the runner's settle loop ([frame pipeline](frame.md) section 3), so app code runs where the loop's invariants hold, and `laid_out` runs `structural` again before each frame round's `Loaded`, so links a `before_layout` hook or a `Loaded` handler made are attached in the frame. `Loaded` and `SizeChanged` run inside the frame, between layout and composition: "Inside the frame, between layout and drawing (Recommended)" (the user, 2026-12-30), so the frame that first shows a node, or shows its new size, also shows what its handlers did.

`Runner::render` runs rounds between its surface guard and drawing, when the surface needs a frame. Each round lays the surface out and calls `laid_out` with that layout's `resized` list. When that raised anything, the runner drains and repeats the guard (`check_surfaces`, the root among the surfaces, `IsOpen`), so a handler that closes its window or breaks the `Application`'s shape is caught before anything composes, as a `before_layout` hook is. It then applies templates, and when the handlers changed the tree it marks the surfaces for their writes and lays out again. A round that raised nothing, or whose handlers changed nothing, ends the rounds, so a frame whose events have no effect lays out once. The rounds stop after `FRAME_ROUNDS` layouts (8): each round is an incremental layout of the surface, so a chain of handlers that each add a node whose own `Loaded` adds another shows eight levels in its first frame and the rest in the frames after. A deeper chain on every frame is a feedback loop, which `Error::Unsettled { passes: 8 }` names.

The settle loop goes round while a pass raised anything, at most `PASSES` (64) passes. A settle that reaches the cap reports `Error::Unsettled { passes: 64 }` once and returns. It posts no wake and asks for no frame of its own: what the last pass's handlers linked is raised by the next host call, and the writes of every pass, the last one's included, mark the surfaces as writes always do. Both caps report the same variant: lifecycle handlers keep changing the tree, and the app fixes either the same way. The variant is not a failure, so `Error` is `#[non_exhaustive]` and its documentation no longer says every report is one (the user, 2026-12-30: "A new non-fatal `Error::Unsettled { passes }`, reported once through `Runner::report` (Recommended)" and "Yes, mark `Error` non-exhaustive in this change (Recommended)").

One settle pass also ends the hovers of every surface that stops taking input: a surface closed or taken out of the `Application`, and a surface a `Suspended` loss queued. The suspended loss no longer ends its hovers before its settle.

## 5. What a freed node receives

Nothing: "Nothing: a freed node's cleanup goes through its scope (Recommended)" (the user, 2026-12-30). `free` drops a node's handlers with it, so a freed loaded node gets no `Unloaded`, and a node freed before its turn in a pass is skipped. Work a control started belongs to its scope, disposed with the node. `Unloaded` is for a node that leaves the tree alive.

## 6. No class hook

Lifecycle events are not input: `InputEvent` and `Element::on_event` are unchanged, and `Lifecycle` raises through the plain `RoutedEvent::raise` ("No class hook; lifecycle events go through plain routed events (Recommended)", the user, 2026-12-30).

## 7. Testing

| Crate | Tests |
| --- | --- |
| `artic-layout` | `a_resized_leaf_is_listed_with_both_sizes` |
| `artic-core` | the link log tests of `tree::tests`: each entry family logs, a relink logs once, a logical-only link logs nothing, a freed child is not returned |
| `artic-element` | the table test of `events`; `tests/lifecycle.rs`: `attached_to_visual_tree_outermost_first`, `a_subtree_built_off_tree_attaches_outermost_first`, `detached_deepest_first_then_unloaded`, `a_relinked_inner_node_detaches_with_its_subtree`, `every_detach_precedes_every_unload`, `unloaded_on_detach`, `loaded_raised_once_after_first_layout`, `loaded_waits_for_a_collapsed_root`, `size_changed_after_arrange_change`, `a_move_inside_the_tree_raises_nothing`, `a_freed_node_receives_nothing`, `a_handler_link_waits_for_the_next_pass` |
| `artic-platform`, through `Runner` | the settle loop: `a_suspended_loss_ends_its_hovers_in_the_settle_pass`, `a_window_removed_from_the_application_is_unloaded`, `a_closed_window_stays_loaded`, `nodes_linked_by_a_task_are_attached_in_the_same_settle`, `a_settle_that_reaches_the_cap_reports_unsettled`; the frame rounds: `loaded_runs_before_the_frame_composes`, `a_loaded_write_lays_out_again_in_the_same_frame`, `size_changed_runs_in_the_frame_that_resized`, `frame_rounds_stop_at_the_cap`, `a_frame_sums_its_rounds_stats`, and the three guard tests for a handler that closes its window, frees the surface root or breaks the `Application`'s shape |

Benchmarks time the log's writes and its take, `Lifecycle::structural` and `laid_out` for attaches, a built subtree, detaches, loads, pending nodes under another surface and resizes, the settle loop's pass with and without lifecycle work, and the frame's rounds.

## 8. Pull requests

| PR | Contents | Done when |
| --- | --- | --- |
| B | this document; the five descriptors and `SizeChangedEventArgs`, the link log, `Resized`, `Lifecycle`, the settle loop's general pass, the `Pipeline` split and the frame rounds, `Error::Unsettled` | the tests in section 7 |
