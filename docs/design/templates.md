# Design: control templates

Issue #84. Related work includes [elements](element.md), the [frame pipeline](frame.md) and [loader values](loader-values.md).

A control can change its appearance without changing the code that handles input. For example, a button can show a different border when the theme changes. The button stays in the tree. Its template builds the subtree that draws the border.

## 1. The value and the control

| Piece | Crate | Purpose |
| --- | --- | --- |
| `ControlTemplate` | `artic-registry` | Pairs a target type with a factory for one instance |
| `TemplateInstance` | `artic-registry` | Gives the factory's caller a root and the instance's own `Names` |
| `TemplateError` | `artic-registry` | Reports why a fallible factory could not build an instance |
| `TemplateLimits` | `artic-element` | Sets the round limit and the node budget for each origin control |
| `TemplateState` | `artic-element` | Holds the template property and the instance in use |
| `Templated` | `artic-element` | Gives the control its `template()` accessor |
| `TemplateCx` | `artic-element` | Finds the instance's named parts while the control's hook runs |

`artic-element` re-exports `ControlTemplate`, `TemplateInstance` and `TemplateError`. A control declares a `TemplateState` field with `#[element(state)]` and `#[ui(flatten)]`. The first attribute lets the pass reach the state through `Element` and gives the control `HasState<TemplateState>`, hence `Templated`. The second registers the property and lets the tree visit it.

The property holds an `Option<ControlTemplate>`. A built-in template uses a Rust factory function in the control's crate. The factory uses the builder API to create the subtree. Mark the control with `#[ui(override_defaults)]` and call `self.template().set_default(Some(template))` in `OverrideDefaults::override_defaults`. A local value takes precedence over that default. The first built-in controls to use templates follow in #87. Styles (#109) and the theme (#117) can then supply templates at higher levels.

## 2. Before layout

The template property affects `Affects::TEMPLATE`. The tree queues a node with that property when it allocates the node, so even a built-in template runs on the first frame. A later write queues it when the effective value changes. Plain nodes skip this stage.

`Runner` calls `apply_templates` after the surface's `before_layout` hooks and before the second drain. `Headless::run` calls it before layout too. Both pass `TemplateLimits::default()` and read the template outside an observer. A stale root applies nothing. The style and template passes can feed each other. A style can set a template, and the new nodes can match a selector. Issue #110 covers how the two passes settle.

Each round takes the queued nodes under the visual root. A node outside the subtree stays queued until a pass reaches it. A node without an element or template state skips the rest of the round. Each control that the pass creates or queues gets its turn in the next round.

A hundred nested controls already in the tree can all apply in one round. A factory that keeps building another copy of its control adds a round per level. A hook that keeps setting a fresh template on its control does the same. The pass takes any remaining requests under the root and stops after `max_rounds()` rounds (64 by default). If work remains, the pass records one refusal for the round limit, discards the remaining requests and keeps the instances already applied.

Each control queued from outside the pass starts its own node budget. That control is the origin for every node its factory creates. A new control that builds another instance shares its origin's budget, even when it runs in a later round. Adding independent controls to the app does not use up another control's budget.

The default `max_nodes()` allows 65,536 allocations per origin. Each factory call counts every node it allocates, even one it frees or takes before returning. The pass checks the count after the factory returns, so the limit cannot stop a single call from allocating more. An exact fit succeeds. If the next instance would exceed the limit, the pass refuses it. It skips the remaining requests for that origin and continues with other origins. Once the pass finishes, debug builds report all refusals in a single panic.

Call `with_max_rounds` or `with_max_nodes` on `TemplateLimits` to change either limit for a pass.

A node drawn by its parent forwards its marks to that parent. Such a node cannot have its own template. Inline runs use this arrangement.

## 3. Building and replacing an instance

1. Read the property. A clone shares the same factory and compares equal, so reapplying the current value does nothing. Creating a fresh template from the same function gives a distinct value. An effective value of `None` removes the current instance.
2. Check the control against the template's exact target type. Run the factory in a fresh reactive scope. `ControlTemplate::new::<T>` takes a factory that returns an instance. `ControlTemplate::fallible::<T>` also lets the factory return a `TemplateError`.
3. Check that the control and root are still live, the factory call created every node in the instance and the root has no parent in either tree. Link the new root as a visual child of the control. It has no logical parent.
4. Store the new instance. Free the previous root if it still exists, then dispose its scope. Call `on_apply_template` in the new scope.

The factory receives the tree and the control's ID. It builds a fresh subtree with its own names and leaves the root unlinked. It must not free, link or modify the control or the earlier instance. The pass uses `UiTree::record_allocations` to track the nodes the factory creates.

The pass refuses a wrong target before the factory runs. The pass also refuses an instance if the factory returns an error, frees the control, returns a freed or linked root or exceeds the node budget. If the instance holds any node the factory call did not create, the pass refuses the instance and leaves that node alive.

On refusal, the pass first detaches any pre-existing child from a parent the factory created, in each tree where they are linked. The child keeps its subtree and its owner. The pass then frees the recorded nodes in allocation order, skipping any that the factory or an earlier free already removed. Finally it disposes the new scope.

Both builds consume the request and perform the same cleanup. A first refusal leaves the control without an instance. A refused replacement keeps the earlier instance and its scope. The pass cannot restore a control the factory itself freed.

After the pass finishes, debug builds panic once if the pass refused any requests. The message gives the total, lists the first ten reasons and counts any others. Release builds drop the list.

If a factory panics, the pass cleans up the nodes and scope of that attempt and resumes the original panic immediately. Taking the queue already cleared the template stage, so the remaining requests in that round stay unapplied. A factory or hook panic resumes at once, so refusals recorded earlier in that pass are not reported.

The instance's scope owns the reactive nodes created by the factory and the hook, including the properties of the subtree. Explicit removal follows the same order as replacement, freeing the root before disposing the scope. Dropping the control disposes the scope if the reactive runtime is still reachable.

## 4. Finding parts

`ElementImpl::on_apply_template` receives a `TemplateCx` for the new instance. Before the hook borrows the control mutably, the pass records the type and ID of each live named node. This lets the hook find parts while the tree still owns the control. For example, `cx.part::<Border>("PART_Body")` asks for a typed handle to the border. Names match exactly, including case. A nested instance has its own names. The outer control cannot look up the nested instance's parts.

| Lookup | Debug build | Release build |
| --- | --- | --- |
| Either method, matching part | `Some(Handle<T>)` | `Some(Handle<T>)` |
| `part`, missing name | `None` | `None` |
| `required_part`, missing name | Panic naming the control and part | `None` |
| Either method, wrong type | Panic naming the control, part and both types | `None` |

The hook runs after the new root is linked. A failed lookup in a release build leaves that instance in place. The diagnostic uses `an unregistered type` when the element table has no name for the part's type.

Issue #84 also covers supplying these factories through the XAML compiler and runtime loader in a later change.
