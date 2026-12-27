use crate::defer::defer;
use crate::reactive::runtime::nodes::NodeKind;
use crate::reactive::runtime::{Node, RUNTIME, Runtime, ScopeId, SignalId};

impl Runtime {
    pub fn create_scope(parent: Option<ScopeId>) -> ScopeId {
        RUNTIME.with(|runtime| runtime.scopes.alloc(parent))
    }

    pub fn contains_scope(scope_id: ScopeId) -> bool {
        RUNTIME.with(|runtime| runtime.scopes.contains(scope_id))
    }

    pub fn run_in_scope<TResult>(scope_id: ScopeId, action: impl FnOnce() -> TResult) -> TResult {
        RUNTIME.with(|runtime| runtime.scopes.push_active(scope_id));
        let _active = defer(|| RUNTIME.with(|runtime| runtime.scopes.pop_active()));
        action()
    }

    #[cfg(test)]
    pub fn child_count(scope_id: ScopeId) -> usize {
        RUNTIME.with(|runtime| runtime.scopes.child_count(scope_id))
    }

    #[cfg(test)]
    pub fn owned_count(scope_id: ScopeId) -> usize {
        RUNTIME.with(|runtime| runtime.owned(scope_id).len())
    }

    #[cfg(test)]
    pub fn active_scope() -> Option<ScopeId> {
        RUNTIME.with(|runtime| runtime.scopes.active())
    }

    /// Frees `scope_id` after what it owns. A value dropped meanwhile may dispose the same scope,
    /// which is then already gone when its own clearing returns.
    pub fn dispose_scope(scope_id: ScopeId) {
        if !RUNTIME.with(|runtime| runtime.scopes.contains(scope_id)) {
            return;
        }
        Self::clear_scope(scope_id);
        RUNTIME.with(|runtime| {
            if !runtime.scopes.contains(scope_id) {
                return;
            }
            if let Some(parent) = runtime.scopes.parent(scope_id) {
                runtime.scopes.remove_child(parent, scope_id);
            }
            runtime.scopes.free(scope_id);
        });
    }

    /// Disposes what `scope_id` owns, child scopes first, then effects, memos and signals, until it
    /// owns nothing: a Drop run meanwhile may make new nodes in it, and those go too. Each pass
    /// frees every node `owned` listed or ends the list at a gone one, so the loop ends.
    pub(super) fn clear_scope(scope_id: ScopeId) {
        loop {
            let (children, nodes) = RUNTIME.with(|runtime| {
                if !runtime.scopes.contains(scope_id) {
                    return (Vec::new(), Vec::new());
                }
                (
                    runtime.scopes.take_children(scope_id),
                    runtime.owned(scope_id),
                )
            });
            if children.is_empty() && nodes.is_empty() {
                return;
            }
            for child in children {
                Self::dispose_scope(child);
            }
            let mut nodes: Vec<(NodeKind, Node)> = RUNTIME.with(|runtime| {
                nodes
                    .into_iter()
                    .filter_map(|node| Some((runtime.nodes.kind(node)?, node)))
                    .collect()
            });
            nodes.sort_by_key(|(kind, _)| match kind {
                NodeKind::Effect => 0,
                NodeKind::Memo => 1,
                NodeKind::Signal => 2,
            });
            for (_, node) in nodes {
                Self::dispose_node(node);
            }
        }
    }

    /// The nodes `scope_id` lists, oldest first.
    #[cfg(test)]
    pub fn owned_nodes(scope_id: ScopeId) -> Vec<Node> {
        RUNTIME.with(|runtime| runtime.owned(scope_id))
    }

    /// Frees `node` as its owner's disposal does.
    #[cfg(test)]
    pub fn dispose_node_of(node: Node) {
        Self::dispose_node(node);
    }

    /// Frees `node`'s slot and leaves its owner's list as it was.
    #[cfg(test)]
    pub fn free_without_disowning(node: Node) {
        RUNTIME.with(|runtime| runtime.nodes.free_slot(node));
    }

    /// Checks every live scope's list as it is stored, without the cut `owned` makes: each node it
    /// reaches is live, lists that scope, and has the node before it as `previous`; the first has
    /// none; no node is reached twice; and every live node that lists a live scope is reached.
    #[cfg(test)]
    pub fn assert_owner_lists_intact() {
        RUNTIME.with(|runtime| {
            let mut reached = std::collections::HashSet::new();
            for scope in runtime.scopes.ids() {
                let (mut previous, mut at) = (None, runtime.scopes.first(scope));
                while let Some(node) = at {
                    let (owner, before, after) = runtime
                        .nodes
                        .owner_links(node)
                        .expect("a listed node is live and lists a scope");
                    assert_eq!((owner, before), (scope, previous), "a link out of step");
                    assert!(reached.insert(node), "a node is listed twice");
                    (previous, at) = (Some(node), after);
                }
            }
            for node in runtime.nodes.listed_nodes() {
                let (owner, ..) = runtime.nodes.owner_links(node).expect("a listed node");
                assert!(
                    !runtime.scopes.contains(owner) || reached.contains(&node),
                    "a live node its scope's list does not reach"
                );
            }
        });
    }

    /// Frees one signal and cuts its edges, whatever scope owns it. A stale id frees nothing.
    pub fn dispose_signal(signal_id: SignalId) {
        Self::dispose_node(signal_id.into());
    }

    /// During thread teardown the runtime itself may already be dropping its nodes.
    pub(crate) fn dispose_signal_if_reachable(signal_id: SignalId) {
        let _ = RUNTIME.try_with(|_| Self::dispose_signal(signal_id));
    }

    /// During thread teardown the runtime itself may already be dropping its nodes.
    pub(crate) fn dispose_scope_if_reachable(scope_id: ScopeId) {
        let _ = RUNTIME.try_with(|_| Self::dispose_scope(scope_id));
    }

    /// Frees `node` and cuts its edges; a memo or an effect disposes the scope its runs own first,
    /// and an effect leaves the pending list. A stale id frees nothing. This is the one way a node
    /// goes: `Nodes::remove` takes it out of its owner's list in the same step that frees its slot,
    /// so a scope's list never names a node that is gone, and the scope takes the new head when the
    /// node headed it.
    fn dispose_node(node: Node) {
        let parts = RUNTIME.with(|runtime| runtime.nodes.observer_parts(node));
        if let Some((scope, _)) = parts {
            Self::dispose_scope(scope);
        }
        let removed = RUNTIME.with(|runtime| {
            if let Some((_, Some(seq))) = parts {
                runtime.scheduler.remove_pending(seq);
            }
            let removed = runtime.nodes.remove(node);
            if let Some((scope, first)) = removed.as_ref().and_then(|removed| removed.head) {
                runtime.scopes.set_first(scope, first);
            }
            removed
        });
        drop(removed);
    }
}

impl Runtime {
    /// Makes the active scope, if there is one, the owner of `node`, at the head of its list. A
    /// scope disposed during its own run owns nothing more: what is made in it lives until disposed
    /// on its own. The list holds live nodes only: `dispose_node` is the one way a node leaves it,
    /// by being freed.
    pub(super) fn own(&self, node: Node) {
        if let Some(scope) = self
            .scopes
            .active()
            .filter(|scope| self.scopes.contains(*scope))
        {
            self.nodes.link(node, scope, self.scopes.first(scope));
            self.scopes.set_first(scope, Some(node));
        }
    }

    /// The nodes `scope_id` owns, oldest first, all live. The list holds no node whose slot is
    /// gone, so the walk reaches the end of it; a gone node found anyway ends the list there, in
    /// the scope's head or the last live node's `next`, the same in every build, so that the
    /// walk after it finds only what is left and `clear_scope` ends.
    fn owned(&self, scope_id: ScopeId) -> Vec<Node> {
        let mut owned = Vec::new();
        let mut at = self.scopes.first(scope_id);
        while let Some(node) = at {
            let Some(next) = self.nodes.next_owned(node) else {
                match owned.last() {
                    Some(last) => self.nodes.end_list_at(*last),
                    None => self.scopes.set_first(scope_id, None),
                }
                break;
            };
            owned.push(node);
            at = next;
        }
        owned.reverse();
        owned
    }
}
