use crate::arena::{Arena, SlotId};
use crate::reactive::runtime::{Node, position};
use std::cell::RefCell;
use std::mem::take;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub struct ScopeId(SlotId);

struct ScopeSlot {
    parent: Option<ScopeId>,
    /// Where the scope sat in its parent's `children` when it was added or last moved there. It
    /// goes stale once the parent's list is taken whole, so it is trusted only when the list
    /// still holds the scope there.
    at: u32,
    children: Vec<ScopeId>,
    /// The newest node the scope owns, the head of a list through the nodes' slots.
    first: Option<Node>,
}

pub struct ScopeStore {
    slots: RefCell<Arena<ScopeSlot>>,
    active: RefCell<Vec<ScopeId>>,
}

impl ScopeStore {
    pub const fn new() -> Self {
        Self {
            slots: RefCell::new(Arena::new()),
            active: RefCell::new(Vec::new()),
        }
    }

    /// A new scope under `parent`, or a root when `parent` is `None` or already gone.
    pub fn alloc(&self, parent: Option<ScopeId>) -> ScopeId {
        let mut slots = self.slots.borrow_mut();
        let parent = parent.filter(|parent| slots.contains(parent.0));
        let at = parent.map_or(0, |parent| {
            slots.get(parent.0).map_or(0, |slot| slot.children.len())
        });
        let scope_id = ScopeId(slots.alloc(ScopeSlot {
            parent,
            at: position(at),
            children: Vec::new(),
            first: None,
        }));
        if let Some(slot) = parent.and_then(|parent| slots.get_mut(parent.0)) {
            slot.children.push(scope_id);
        }
        scope_id
    }

    pub fn free(&self, scope_id: ScopeId) {
        self.slots.borrow_mut().free(scope_id.0);
    }

    pub fn contains(&self, scope_id: ScopeId) -> bool {
        self.slots.borrow().contains(scope_id.0)
    }

    pub fn count(&self) -> usize {
        self.slots.borrow().len()
    }

    pub fn parent(&self, scope_id: ScopeId) -> Option<ScopeId> {
        self.with_slot(scope_id, |slot| slot.parent)
    }

    /// Takes `child_id` out of `scope_id`'s children by a swap and points the sibling that took
    /// its place at the new position. Does nothing when the list no longer holds the child where
    /// it was put: the parent's list was taken whole, and the child already left it.
    pub fn remove_child(&self, scope_id: ScopeId, child_id: ScopeId) {
        let mut slots = self.slots.borrow_mut();
        let Some(at) = slots.get(child_id.0).map(|child| child.at as usize) else {
            return;
        };
        let Some(parent) = slots.get_mut(scope_id.0) else {
            return;
        };
        if parent.children.get(at) != Some(&child_id) {
            return;
        }
        parent.children.swap_remove(at);
        let Some(moved) = parent.children.get(at).copied() else {
            return;
        };
        if let Some(moved) = slots.get_mut(moved.0) {
            moved.at = position(at);
        }
    }

    #[cfg(test)]
    pub fn ids(&self) -> Vec<ScopeId> {
        self.slots.borrow().ids().map(ScopeId).collect()
    }

    #[cfg(test)]
    pub fn child_count(&self, scope_id: ScopeId) -> usize {
        self.with_slot(scope_id, |slot| slot.children.len())
    }

    pub fn take_children(&self, scope_id: ScopeId) -> Vec<ScopeId> {
        self.with_slot(scope_id, |slot| take(&mut slot.children))
    }

    pub fn first(&self, scope_id: ScopeId) -> Option<Node> {
        self.with_slot(scope_id, |slot| slot.first)
    }

    /// Makes `first` the head of `scope_id`'s list. A scope already gone has no list to change: a
    /// node made while its scope was being freed outlives it.
    pub fn set_first(&self, scope_id: ScopeId, first: Option<Node>) {
        if let Some(slot) = self.slots.borrow_mut().get_mut(scope_id.0) {
            slot.first = first;
        }
    }

    pub fn push_active(&self, scope_id: ScopeId) {
        self.active.borrow_mut().push(scope_id);
    }

    pub fn pop_active(&self) {
        self.active.borrow_mut().pop();
    }

    pub fn active(&self) -> Option<ScopeId> {
        self.active.borrow().last().copied()
    }

    fn with_slot<TResult>(
        &self,
        scope_id: ScopeId,
        action: impl FnOnce(&mut ScopeSlot) -> TResult,
    ) -> TResult {
        let mut slots = self.slots.borrow_mut();
        action(
            slots
                .get_mut(scope_id.0)
                .expect("scope slot not found for the specified id"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use static_assertions::const_assert_eq;

    const_assert_eq!(std::mem::size_of::<ScopeSlot>(), 48);

    // Removing a child that is already gone leaves its parent's list as it was.
    #[test]
    fn removing_a_gone_child_changes_nothing() {
        let store = ScopeStore::new();
        let parent = store.alloc(None);
        let child = store.alloc(Some(parent));
        store.free(child);

        store.remove_child(parent, child);

        assert_eq!(store.child_count(parent), 1);
    }
}
