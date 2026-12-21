//! Each node's event handlers, in subscription order.

use crate::arena::SlotMap;
use crate::event::EventKey;
use crate::reactive::Signal;
use crate::tree::NodeId;
use std::any::Any;
use std::fmt::{self, Debug, Formatter};
use std::marker::PhantomData;
use std::rc::Rc;

type HandlerCell = Signal<Rc<dyn Any>>;

/// A reference to a handler that can outlive its subscription without keeping the handler alive.
pub struct HandlerRef<H> {
    cell: HandlerCell,
    handler_type: PhantomData<fn() -> H>,
}

impl<H> Clone for HandlerRef<H> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<H> Copy for HandlerRef<H> {}

impl<H> Debug for HandlerRef<H> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("HandlerRef")
            .field(&self.cell)
            .finish()
    }
}

impl<H: 'static> HandlerRef<H> {
    /// Returns the handler without tracking a reactive dependency, or `None` if its node was
    /// freed, its scope was disposed or the stored value has another type.
    #[must_use]
    pub fn get(self) -> Option<Rc<H>> {
        if !self.cell.is_alive() {
            return None;
        }
        self.cell.with_untracked(Rc::clone).downcast().ok()
    }
}

/// Each cell belongs to the scope active at subscription and is also disposed with its node.
#[derive(Debug, Default)]
pub(super) struct Handlers {
    values: SlotMap<Vec<(EventKey, HandlerCell)>>,
}

impl Handlers {
    pub(super) const fn new() -> Self {
        Self {
            values: SlotMap::new(),
        }
    }

    pub(super) fn insert<H: 'static>(&mut self, node: NodeId, event: EventKey, handler: H) {
        let entry = || (event, HandlerCell::new(Rc::new(handler)));
        match self.values.get_mut(node.0) {
            Some(handlers) => {
                handlers.retain(|(_, cell)| cell.is_alive());
                handlers.push(entry());
            }
            None => self.values.insert(node.0, vec![entry()]),
        }
    }

    pub(super) fn of<H>(
        &self,
        node: NodeId,
        event: EventKey,
    ) -> impl Iterator<Item = HandlerRef<H>> {
        self.values
            .get(node.0)
            .into_iter()
            .flatten()
            .filter(move |(key, cell)| *key == event && cell.is_alive())
            .map(|&(_, cell)| HandlerRef {
                cell,
                handler_type: PhantomData,
            })
    }

    pub(super) fn remove(&mut self, node: NodeId) {
        if let Some(handlers) = self.values.remove(node.0) {
            for (_, cell) in handlers {
                cell.dispose();
            }
        }
    }

    /// How many entries `node` stores, including cells their scopes have disposed.
    #[cfg(test)]
    pub(super) fn count(&self, node: NodeId) -> usize {
        self.values.get(node.0).map_or(0, Vec::len)
    }
}
