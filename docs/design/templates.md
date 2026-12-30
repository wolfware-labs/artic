# Design: control templates

Issue #84. Related work includes [elements](element.md), the [frame pipeline](frame.md) and [loader values](loader-values.md).

A control can change its appearance without changing the code that handles input. For example, a button can show a different border when the theme changes. The button stays in the tree. Its template builds the subtree that draws the border.

## 1. The value and the control

| Piece | Crate | Purpose |
| --- | --- | --- |
| `ControlTemplate` | `artic-registry` | Pairs a target type with a factory for one instance |
| `TemplateInstance` | `artic-registry` | Gives the factory's caller a root and the instance's own `Names` |
| `TemplateError` | `artic-registry` | Reports why a fallible factory could not build an instance |
| `UiTree::build_owned`, `UiTree::owner` | `artic-core` | Run a factory in a scope that lists the nodes it creates and remembers their owner |
| `UiTree::adopt_build`, `UiTree::remove_build`, `UiTree::discard_build`, `UiTree::has_build` | `artic-core` | Record a finished build and its reactive scope for its owner, remove one by a single rule (a refused build too), and ask whether an owner has one |
| `TemplateLimits` | `artic-element` | Sets the round limit and the node budget for each origin control |
| `TemplateState` | `artic-element` | Holds the template property and the template of the instance in use |
| `Templated` | `artic-element` | Gives the control its `template()` accessor |
| `TemplateCx` | `artic-element` | Finds the instance's named parts while the control's hook runs |
| `templated_parent` | `artic-element` | Names a node's owner: the control for its instance's own nodes |

`artic-element` re-exports `ControlTemplate`, `TemplateInstance` and `TemplateError`. A control declares a `TemplateState` field with `#[element(state)]` and `#[ui(flatten)]`. The first attribute lets the pass reach the state through `Element` and gives the control `HasState<TemplateState>`, hence `Templated`. The second registers the property and lets the tree visit it.

The property holds an `Option<ControlTemplate>`. An instance owns exactly the nodes its factory created. `templated_parent` returns the node's owner. That is the control the instance was built for, for each node the factory created directly, and the owning node, such as a part, for a node the factory built in a nested scope that part owns. It returns `None` for a node built outside any build scope or in a scope with no owner, such as the app's own, and `x` for a node built with `build_owned(Some(x), ..)`. #85 decides whether a binding resolves past an owning part up to the control. A built-in template uses a Rust factory function in the control's crate. The factory uses the builder API to create the subtree. Mark the control with `#[ui(override_defaults)]` and call `self.template().set_default(Some(template))` in `OverrideDefaults::override_defaults`. A local value takes precedence over that default. The first built-in controls to use templates follow in #87. Styles (#109) and the theme (#117) can then supply templates at higher levels.

**Inheritance.** A part inherits from its control. The root of an instance is linked only visually under the control, and the tree takes the control as the root's inheritance parent because it is the node the root was built for (`UiTree::inheritance_parent`). Parts reach the root through their logical links as usual. So `IsEnabled`, fonts and every other inheritable property, field or attached value, flow from the control or from its logical ancestors into the instance, and a replacement instance follows the control the same way. Resource lookup does not follow the bridge yet; it will call the same function.

## 2. Before layout

The template property affects `Affects::TEMPLATE`. The tree queues a node with that property when it allocates the node, so even a built-in template runs on the first frame. A later write queues it when the effective value changes. Plain nodes skip this stage.

`Runner` calls `apply_templates` after the surface's `before_layout` hooks and before the second drain. `Headless::run` calls it before layout too. Both pass `TemplateLimits::default()` and read the template outside an observer. The runner also applies the templates under a surface before it measures the surface to size its window, when the window opens and in each reconcile. A stale root applies nothing. The pass panics, in both builds and before any factory runs, if a build scope is open: run it after `build_owned` returns. The style and template passes can feed each other. A style can set a template, and the new nodes can match a selector. Issue #110 covers how the two passes settle.

Each round takes the queued nodes under the visual root. A node outside the subtree stays queued until a pass reaches it. A node without an element or template state skips the rest of the round. Each control that the pass creates or queues gets its turn in the next round.

A hundred nested controls already in the tree can all apply in one round. A factory that keeps building another copy of its control adds a round per level. A hook that keeps setting a fresh template on its control does the same. The pass takes any remaining requests under the root and stops after `max_rounds()` rounds (64 by default). If work remains, the pass records one refusal for the round limit, discards the remaining requests and keeps the instances already applied.

Each control queued from outside the pass starts its own node budget. That control is the origin for every node its factory creates. A new control that builds another instance shares its origin's budget, even when it runs in a later round. Adding independent controls to the app does not use up another control's budget.

The default `max_nodes()` allows 65,536 allocations per origin. Each factory call counts every node it creates, even one it frees or takes before returning. The pass checks the count after the factory returns, so the limit cannot stop a single call from creating more. An exact fit succeeds. If the next instance would exceed the limit, the pass refuses it. It skips the remaining requests for that origin and continues with other origins. Once the pass finishes, debug builds report all refusals in a single panic.

Call `with_max_rounds` or `with_max_nodes` on `TemplateLimits` to change either limit for a pass.

A node drawn by its parent forwards its marks to that parent. Such a node cannot have its own template. Inline runs use this arrangement.

## 3. Building and replacing an instance

1. Read the property. A clone shares the same factory and compares equal, so reapplying the current value does nothing. Creating a fresh template from the same function gives a distinct value. An effective value of `None` removes the current instance. An instance that the app's free of one of its nodes removed is built again, even for an equal value.
2. Check the control against the template's exact target type. Build in an owned scope: run the factory, owned by the control, in a fresh reactive scope. `ControlTemplate::new::<T>` takes a factory that returns an instance. `ControlTemplate::fallible::<T>` also lets the factory return a `TemplateError`.
3. Check the result. The root and every name must point to a live node the factory created, no name may be given twice, every node the factory created must be owned by the control or by a node the factory created (a nested build scope must be owned by one of those), the root must have no parent in either tree, and every live node the factory created must be the root or reachable from it through child links of either tree. Link the new root as a visual child of the control. It has no logical parent.
4. Swap. Remove the earlier instance through the tree, adopt the new build, store its template, and call `on_apply_template` in the new scope.

The tree owns the removal rule, and one rule serves a refusal, a replacement and an explicit clear. It frees the nodes the instance owns that are still live, then disposes its scope. A node the app linked under one of them after the apply is detached first and kept, with its own subtree. Freeing the control reclaims every node the instance owns wherever the app linked it, as a removal does, and frees with them what the app linked under them, as any free does; a removal detaches and keeps those. The instance of a control the factory created goes with that control.

When the app frees a node of an instance, whether its root, a part, a node of a scope a part owns, or an app node the root was moved under, the tree removes the instance inside that free, as a removal does: it frees the rest, keeps and detaches an app node linked under it, disposes its scope, and queues the control for the template stage. The next pass builds the instance again, even for an equal value. A node built for a part after the apply, with `build_owned(Some(<the part>), ..)`, is not one of the instance's own nodes, so freeing it removes nothing.

Code that creates nodes for an instance after the apply, such as a presenter's generated content, builds them with `build_owned(Some(<the node that owns them>), ..)` so they belong to the instance and go with it. A node built outside a scope and linked in stays its creator's to free.

Four outcomes are refusals: a wrong target, which the pass finds before the factory runs; an error from a fallible factory; a node budget exceeded; and the round limit. A refusal removes only what the attempt created, consumes the request and keeps the earlier instance and its scope. A first refusal leaves the control without an instance. After the pass finishes, debug builds panic once if it refused any requests. The message gives the total, lists the first ten reasons and counts any others. Release builds drop the list.

A factory's own panic is cleaned up the same way and resumes at once, so refusals recorded earlier in that pass are not reported. Taking the queue already cleared the template stage, so the remaining requests in that round stay unapplied.

The instance's scope owns the reactive nodes created by the factory and the hook, including the properties of the subtree. The tree disposes it with the instance's record: when the instance is removed, when the app's free of one of its nodes removes it, and when the control is freed or the tree is dropped, where it does so only if the reactive runtime is still reachable.

## 4. Finding parts

`ElementImpl::on_apply_template` receives a `TemplateCx` for the new instance. Before the hook borrows the control mutably, the pass records the type and ID of each live named node. This lets the hook find parts while the tree still owns the control. For example, `cx.part::<Border>("PART_Body")` asks for a typed handle to the border. Names match exactly, including case. A nested instance has its own names. The outer control cannot look up the nested instance's parts. Every name is unique and points to a live node the instance's own factory created.

| Lookup | Debug build | Release build |
| --- | --- | --- |
| Either method, matching part | `Some(Handle<T>)` | `Some(Handle<T>)` |
| `part`, missing name | `None` | `None` |
| `required_part`, missing name | Panic naming the control and part | `None` |
| Either method, wrong type | Panic naming the control, part and both types | `None` |

The hook runs after the new root is linked. A failed lookup in a release build leaves that instance in place. The diagnostic uses `an unregistered type` when the element table has no name for the part's type.

## 5. The factory contract

A factory is trusted code: the app's Rust, generated Rust or artic's own loader. Breaking its contract is a bug, so it panics in both builds, where it happens, and the pass keeps the earlier instance.

A factory receives the tree and the control's ID, for reading only. It builds a fresh subtree with its own names and returns the root unlinked. It runs in `UiTree::build_owned`, which allows a structural write only on nodes that scope created. `add_child`, `insert_child`, `link`, `link_both`, `unlink_both`, `detach`, `free` and `take` panic at the caller's line on any other live node, before they change anything. A write that returns an error instead of linking changes nothing and does not panic.

The scope does not guard reads, `get_mut`, property writes, attached values, handlers or dirty marks. None of them changes which nodes an instance holds, and leaving them unguarded keeps the hot paths of the tree as they are.

After the factory returns, the pass panics if the root was not created by the call, is not live or has a parent, or if a node it created is still live and neither the root nor reachable from it through child links of either tree, or if a name points to a node the call did not create or that is no longer live, or is given twice, or if it created a node whose owner is neither the control nor a node it created, such as one built in a nested scope with no owner or owned by the earlier instance. The pass first removes what the attempt created.

The node budget is charged after the call returns, so one call is bounded by its own code. Controls built by a loaded factory are bounded by the checked document, whose size the parser's limits cap.

Issue #84 also covers supplying these factories through the XAML compiler and runtime loader in a later change.
