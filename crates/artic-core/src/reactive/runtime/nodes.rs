//! Every reactive node in one arena, each slot holding the node's kind, its edges and, for a memo
//! or an effect, its observer state; each signal's and memo's value in a map of its own beside it.

use crate::arena::{Arena, SlotId, SlotMap};
use crate::reactive::runtime::value_cell::ValueCell;
use crate::reactive::runtime::{ScopeId, position};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub struct Node(SlotId);

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub struct SignalId(Node);

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash)]
pub struct MemoId(Node);

impl From<SignalId> for Node {
    fn from(signal_id: SignalId) -> Node {
        signal_id.0
    }
}

impl From<MemoId> for Node {
    fn from(memo_id: MemoId) -> Node {
        memo_id.0
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum NodeKind {
    Signal,
    Memo,
    Effect,
}

/// What an observer is for: a memo's run computes the value [`Nodes::values`] keeps for it, an
/// effect runs in the order it was created.
pub enum Job {
    Memo,
    Effect { seq: u64 },
}

/// A memo or an effect: what it runs, and where it is in running it.
pub struct Observer {
    pub job: Job,
    pub run: Rc<dyn Fn(Node)>,
    pub dirty: bool,
    /// The epoch the observer was last found up to date in, which counts only while it isn't dirty:
    /// until a signal is written again, it needn't check its sources.
    pub verified: u64,
    pub running: bool,
    /// The scope that owns what the observer's runs create, cleared before each run.
    pub scope: ScopeId,
}

impl Observer {
    fn seq(&self) -> Option<u64> {
        match self.job {
            Job::Effect { seq } => Some(seq),
            Job::Memo => None,
        }
    }
}

/// A signal's sink: the mark a change that reaches the signal calls.
pub type Sink = Rc<dyn Fn()>;

enum Kind {
    /// A signal, and its sink if it has one: a `mark` called when a visible write reaches the
    /// signal or the source it is linked to. Its value is in [`Nodes::values`].
    Signal {
        sink: Option<Sink>,
    },
    Observer(Observer),
}

/// The scope that owns a node, and the node's neighbors in that scope's list.
#[derive(Clone, Copy)]
struct Owner {
    scope: ScopeId,
    previous: Option<Node>,
    next: Option<Node>,
}

/// What a reader keeps of one edge: the source, and where the reader sits in that source's
/// subscribers. When the reader `t` has `sources[j]` equal to `Some(Edge { node: s, at: i })`, then
/// `s.subscribers[i]` is `Subscriber { node: t, at: j }`: each end holds the other's position, so
/// an edge is reached from either end without a search.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Edge {
    node: Node,
    at: u32,
}

/// What a source keeps of one edge: the reader, and where the source sits in that reader's
/// sources. The mirror of [`Edge`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Subscriber {
    node: Node,
    at: u32,
}

struct Slot {
    kind: Kind,
    /// What the node reads, in the order of its first reads, each at a position that never moves
    /// while the node lives. `None` marks a source that was freed: it carries no id, which an
    /// arena's generations that wrap could make name another node. A run starts from an empty
    /// list, so a position outlives only the run that made it, and the list is never longer than
    /// the node's last run read.
    sources: Vec<Option<Edge>>,
    /// What reads the node, in no order a caller may rely on: a reader leaves by a swap, and the
    /// entry that fills its place has its mirror in its reader's sources patched. Most nodes have
    /// one reader (a linked inherited property, a signal read by one memo), so the first entry
    /// gets room for exactly one: an entry is 12 bytes, and a `Vec`'s first growth would hold four
    /// (48 bytes) for a list that stays at one. A second reader grows the list as usual.
    subscribers: Vec<Subscriber>,
    owner: Option<Owner>,
}

impl Slot {
    /// The sink of the signal in this slot, if it is a signal with one.
    fn sink(&self) -> Option<&Sink> {
        match &self.kind {
            Kind::Signal { sink, .. } => sink.as_ref(),
            Kind::Observer(_) => None,
        }
    }

    fn node_kind(&self) -> NodeKind {
        match &self.kind {
            Kind::Signal { .. } => NodeKind::Signal,
            Kind::Observer(Observer { job: Job::Memo, .. }) => NodeKind::Memo,
            Kind::Observer(Observer {
                job: Job::Effect { .. },
                ..
            }) => NodeKind::Effect,
        }
    }
}

/// A freed node's value and slot, its closures still in the slot. The value drops first.
pub struct Freed {
    _value: Option<Rc<ValueCell<dyn Any>>>,
    _slot: Slot,
}

/// What [`Nodes::remove`] took out: the node's value and slot to drop, and, when the node headed
/// its owner's list, the scope that owner is and the node that heads the list now, for the
/// runtime to set on the scope.
#[must_use]
pub struct Removed {
    _freed: Freed,
    pub head: Option<(ScopeId, Option<Node>)>,
}

/// The sinks a change reached, to call once nothing in the runtime is borrowed: the changed
/// signal's own, then those of the signals linked below it, each listed with the signal.
#[must_use]
pub struct Marks {
    own: Option<Sink>,
    linked: Vec<(Node, Option<Sink>)>,
}

impl Marks {
    pub fn call(self) {
        let linked = self.linked.into_iter().filter_map(|(_, sink)| sink);
        for mark in self.own.into_iter().chain(linked) {
            mark();
        }
    }
}

/// The most sources a reader checks a new read against itself; past that, the source's readers are
/// checked, which a source read by few is quicker to scan.
const FEW_SOURCES: usize = 8;

pub struct Nodes {
    slots: RefCell<Arena<Slot>>,
    /// Each signal's and memo's value, apart from the slots so that a read reaches it through a
    /// small entry.
    values: RefCell<SlotMap<Rc<ValueCell<dyn Any>>>>,
    next_seq: Cell<u64>,
}

impl Nodes {
    pub const fn new() -> Self {
        Self {
            slots: RefCell::new(Arena::new()),
            values: RefCell::new(SlotMap::new()),
            next_seq: Cell::new(0),
        }
    }

    pub fn alloc_signal<TValue: Any>(&self, value: TValue) -> SignalId {
        let node = self.alloc(Kind::Signal { sink: None });
        self.values
            .borrow_mut()
            .insert(node.0, ValueCell::new(value, "signal"));
        SignalId(node)
    }

    /// Gives `of` a sink. Panics if `of` already has one, or is gone.
    pub fn set_sink(&self, of: SignalId, mark: Sink) {
        match self
            .slots
            .borrow_mut()
            .get_mut(of.0.0)
            .map(|slot| &mut slot.kind)
        {
            Some(Kind::Signal {
                sink: sink @ None, ..
            }) => *sink = Some(mark),
            Some(Kind::Signal { .. }) => panic!("a signal has one sink"),
            Some(Kind::Observer(_)) | None => panic!("signal slot not found for the specified id"),
        }
    }

    /// Makes `of` read `source`, in place of the source it read before, or nothing when `source` is
    /// `None`, so that a change reaching `source` passes on to `of` and the signals linked below
    /// it. Panics if `source` is `of` or linked below it.
    pub fn link_signal(&self, of: SignalId, source: Option<SignalId>) {
        let (of, source) = (of.0, source.map(|source| source.0));
        let mut slots = self.slots.borrow_mut();
        let mut above = source;
        while let Some(signal) = above {
            assert!(signal != of, "a link can't make a cycle");
            above = slots
                .get(signal.0)
                .and_then(|slot| slot.sources.iter().flatten().next())
                .map(|edge| edge.node);
        }
        let Some(read) = slots
            .get_mut(of.0)
            .map(|slot| std::mem::take(&mut slot.sources))
        else {
            return;
        };
        for edge in read.into_iter().flatten() {
            Self::cut_subscriber(&mut slots, edge, of);
        }
        if let Some(source) = source {
            Self::connect(&mut slots, source, of);
        }
    }

    pub fn has_sink(&self, signal_id: SignalId) -> bool {
        self.slots
            .borrow()
            .get(signal_id.0.0)
            .and_then(Slot::sink)
            .is_some()
    }

    pub fn alloc_memo<TValue: Any>(
        &self,
        value: TValue,
        compute: Rc<dyn Fn(MemoId)>,
        scope: ScopeId,
    ) -> MemoId {
        let node =
            self.alloc_observer(Job::Memo, Rc::new(move |node| compute(MemoId(node))), scope);
        self.values
            .borrow_mut()
            .insert(node.0, ValueCell::new(value, "memo"));
        MemoId(node)
    }

    pub fn alloc_effect(&self, run: impl FnMut() + 'static, scope: ScopeId) -> Node {
        let seq = self.next_seq.replace(self.next_seq.get() + 1);
        let run = RefCell::new(run);
        self.alloc_observer(
            Job::Effect { seq },
            Rc::new(move |_| (run.borrow_mut())()),
            scope,
        )
    }

    /// Frees `node`: takes it out of its owner's list, cuts its edges in both directions and frees
    /// its slot, in one step, so that no list names a node whose slot is gone. This is the only way
    /// a slot is freed. Returns its value and what its slot held, which the caller drops once
    /// nothing in the runtime is borrowed, since a value or a closure may use the runtime when
    /// dropped, and the new head of the owner's list when the node headed it. A stale id frees
    /// nothing.
    #[must_use]
    pub fn remove(&self, node: Node) -> Option<Removed> {
        let head = self.unlink(node);
        self.clear_sources(node);
        let mut slots = self.slots.borrow_mut();
        let mut slot = slots.free(node.0)?;
        for subscriber in std::mem::take(&mut slot.subscribers) {
            Self::tombstone(&mut slots, subscriber, node);
        }
        let value = self.values.borrow_mut().remove(node.0);
        Some(Removed {
            _freed: Freed {
                _value: value,
                _slot: slot,
            },
            head,
        })
    }

    /// The scope a memo's or an effect's runs own, and an effect's place in the run order. `None`
    /// for a signal or a stale id.
    pub fn observer_parts(&self, node: Node) -> Option<(ScopeId, Option<u64>)> {
        match &self.slots.borrow().get(node.0)?.kind {
            Kind::Signal { .. } => None,
            Kind::Observer(observer) => Some((observer.scope, observer.seq())),
        }
    }

    pub fn contains(&self, node: Node) -> bool {
        self.slots.borrow().contains(node.0)
    }

    pub fn kind(&self, node: Node) -> Option<NodeKind> {
        self.slots.borrow().get(node.0).map(Slot::node_kind)
    }

    /// How many nodes of `kind` are alive.
    pub fn count(&self, kind: NodeKind) -> usize {
        let slots = self.slots.borrow();
        slots
            .ids()
            .filter(|id| slots.get(*id).is_some_and(|slot| slot.node_kind() == kind))
            .count()
    }

    /// The value of the signal or memo `node`, or `None` once it's freed.
    pub fn value(&self, node: Node) -> Option<Rc<ValueCell<dyn Any>>> {
        self.values.borrow().get(node.0).cloned()
    }

    /// Calls `action` with `node`'s observer state. Panics if `node` is not a live observer.
    pub fn with_observer<TResult>(
        &self,
        node: Node,
        action: impl FnOnce(&mut Observer) -> TResult,
    ) -> TResult {
        let mut slots = self.slots.borrow_mut();
        match slots.get_mut(node.0).map(|slot| &mut slot.kind) {
            Some(Kind::Observer(observer)) => action(observer),
            _ => panic!("observer slot not found for the specified id"),
        }
    }

    /// Puts `node` at the head of `scope`'s list, before `first`, which headed it until now.
    pub fn link(&self, node: Node, scope: ScopeId, first: Option<Node>) {
        let mut slots = self.slots.borrow_mut();
        if let Some(slot) = slots.get_mut(node.0) {
            slot.owner = Some(Owner {
                scope,
                previous: None,
                next: first,
            });
        }
        if let Some(owner) = first.and_then(|first| slots.get_mut(first.0)?.owner.as_mut()) {
            owner.previous = Some(node);
        }
    }

    /// Takes `node` out of its owner's list. When `node` headed it, which is when it has no
    /// `previous`, returns the scope and the node that heads it now. A `previous` that is gone is
    /// left as it is and never makes `node` the head: that would cut every newer node off the list.
    fn unlink(&self, node: Node) -> Option<(ScopeId, Option<Node>)> {
        let mut slots = self.slots.borrow_mut();
        let Owner {
            scope,
            previous,
            next,
        } = slots.get_mut(node.0)?.owner.take()?;
        if let Some(owner) = next.and_then(|next| slots.get_mut(next.0)?.owner.as_mut()) {
            owner.previous = previous;
        }
        let Some(previous) = previous else {
            return Some((scope, next));
        };
        if let Some(owner) = slots
            .get_mut(previous.0)
            .and_then(|slot| slot.owner.as_mut())
        {
            owner.next = next;
        }
        None
    }

    /// The node after `node` in its owner's list: `None` when `node` is gone or lists no scope,
    /// `Some(None)` when it is the last.
    pub fn next_owned(&self, node: Node) -> Option<Option<Node>> {
        Some(self.slots.borrow().get(node.0)?.owner?.next)
    }

    /// Ends `node`'s owner's list at `node`: nothing after it is listed any more.
    pub fn end_list_at(&self, node: Node) {
        if let Some(owner) = self
            .slots
            .borrow_mut()
            .get_mut(node.0)
            .and_then(|slot| slot.owner.as_mut())
        {
            owner.next = None;
        }
    }

    /// The scope that lists `node` and its neighbors in that scope's list, or `None` for a node
    /// that is gone or lists no scope.
    #[cfg(test)]
    pub fn owner_links(&self, node: Node) -> Option<(ScopeId, Option<Node>, Option<Node>)> {
        let owner = self.slots.borrow().get(node.0)?.owner?;
        Some((owner.scope, owner.previous, owner.next))
    }

    /// The live nodes that list a scope.
    #[cfg(test)]
    pub fn listed_nodes(&self) -> Vec<Node> {
        let slots = self.slots.borrow();
        slots
            .ids()
            .filter(|id| slots.get(*id).is_some_and(|slot| slot.owner.is_some()))
            .map(Node)
            .collect()
    }

    /// Frees `node`'s slot and value and nothing else: its owner's list and its edges stay as they
    /// were, as a free that skipped them would leave them.
    #[cfg(test)]
    pub fn free_slot(&self, node: Node) {
        drop(self.slots.borrow_mut().free(node.0));
        drop(self.values.borrow_mut().remove(node.0));
    }

    /// Whether `node` is an observer that has to run again. A signal never runs, and a node that is
    /// gone runs nothing, so neither ever is.
    pub fn is_dirty(&self, node: Node) -> bool {
        match self.slots.borrow().get(node.0).map(|slot| &slot.kind) {
            Some(Kind::Observer(observer)) => observer.dirty,
            Some(Kind::Signal { .. }) | None => false,
        }
    }

    /// Marks the observers that read `node` dirty, and returns the sinks a change to it reaches,
    /// for the runtime to call once nothing is borrowed: its own if it is a signal with one, and
    /// those of the signals linked below it.
    pub fn mark_subscribers_dirty(&self, node: Node) -> Marks {
        let mut slots = self.slots.borrow_mut();
        let own = slots.get(node.0).and_then(Slot::sink).cloned();
        let mut linked = Vec::new();
        let subscribers = slots
            .get_mut(node.0)
            .map(|slot| std::mem::take(&mut slot.subscribers))
            .unwrap_or_default();
        for Subscriber {
            node: subscriber, ..
        } in &subscribers
        {
            match slots.get_mut(subscriber.0).map(|slot| &mut slot.kind) {
                Some(Kind::Observer(observer)) => observer.dirty = true,
                Some(Kind::Signal { sink, .. }) => linked.push((*subscriber, sink.clone())),
                None => {}
            }
        }
        if let Some(slot) = slots.get_mut(node.0) {
            slot.subscribers = subscribers;
        }
        let mut level = 0..linked.len();
        while !level.is_empty() {
            let end = linked.len();
            for index in level {
                let Some(slot) = slots.get(linked[index].0.0) else {
                    continue;
                };
                for Subscriber { node: reader, .. } in &slot.subscribers {
                    if let Some(Kind::Signal { sink, .. }) =
                        slots.get(reader.0).map(|slot| &slot.kind)
                    {
                        linked.push((*reader, sink.clone()));
                    }
                }
            }
            level = end..linked.len();
        }
        Marks { own, linked }
    }

    /// Records that `subscriber` read `source`. A node disposed during its own run records nothing,
    /// so no live node lists a dead one.
    pub fn add_edge(&self, source: Node, subscriber: Node) {
        Self::connect(&mut self.slots.borrow_mut(), source, subscriber);
    }

    /// What `node` reads at `index`: `None` past the end of its sources or for a node that is gone,
    /// `Some(None)` for a source freed since the run that read it, which keeps its place so that
    /// the sources after it stay at theirs.
    pub fn source_at(&self, node: Node, index: usize) -> Option<Option<Node>> {
        let slots = self.slots.borrow();
        let entry = slots.get(node.0)?.sources.get(index)?;
        Some(entry.map(|edge| edge.node))
    }

    /// How many entries `node`'s sources hold, the freed ones included.
    #[cfg(test)]
    pub fn raw_source_count(&self, node: Node) -> usize {
        self.slots
            .borrow()
            .get(node.0)
            .map_or(0, |slot| slot.sources.len())
    }

    pub fn clear_sources(&self, node: Node) {
        let mut slots = self.slots.borrow_mut();
        let Some(sources) = slots
            .get_mut(node.0)
            .map(|slot| std::mem::take(&mut slot.sources))
        else {
            return;
        };
        for edge in sources.into_iter().flatten() {
            Self::cut_subscriber(&mut slots, edge, node);
        }
    }

    /// Records the edge from `source` to `subscriber`, unless the subscriber already reads the
    /// source or one of the two is gone. The shorter list is searched for a duplicate.
    fn connect(slots: &mut Arena<Slot>, source: Node, subscriber: Node) {
        let Some(subscriber_slot) = slots.get_mut(subscriber.0) else {
            return;
        };
        let reads_few = subscriber_slot.sources.len() <= FEW_SOURCES;
        if reads_few
            && subscriber_slot
                .sources
                .iter()
                .flatten()
                .any(|edge| edge.node == source)
        {
            return;
        }
        let at_subscriber = position(subscriber_slot.sources.len());
        let Some(source_slot) = slots.get_mut(source.0) else {
            return;
        };
        if !reads_few
            && source_slot
                .subscribers
                .iter()
                .any(|entry| entry.node == subscriber)
        {
            return;
        }
        let at_source = position(source_slot.subscribers.len());
        if source_slot.subscribers.capacity() == 0 {
            source_slot.subscribers.reserve_exact(1);
        }
        source_slot.subscribers.push(Subscriber {
            node: subscriber,
            at: at_subscriber,
        });
        if let Some(subscriber_slot) = slots.get_mut(subscriber.0) {
            subscriber_slot.sources.push(Some(Edge {
                node: source,
                at: at_source,
            }));
        }
    }

    /// Takes `reader` out of the subscribers of the source `edge` names, by a swap, and points the
    /// edge of the reader whose entry took its place at the new position, through that entry's own
    /// `at`: one patch, however many sources that reader has. The caller drops `reader`'s own edge.
    fn cut_subscriber(slots: &mut Arena<Slot>, edge: Edge, reader: Node) {
        let Edge { node: source, at } = edge;
        let Some(slot) = slots.get_mut(source.0) else {
            return;
        };
        debug_assert_eq!(
            slot.subscribers[at as usize].node, reader,
            "an edge out of step"
        );
        slot.subscribers.swap_remove(at as usize);
        let Some(moved) = slot.subscribers.get(at as usize).copied() else {
            return;
        };
        let moved_edge = slots
            .get_mut(moved.node.0)
            .and_then(|slot| slot.sources.get_mut(moved.at as usize))
            .and_then(Option::as_mut);
        if let Some(moved_edge) = moved_edge {
            moved_edge.at = at;
        }
    }

    /// Marks `reader`'s source at the position `subscriber` holds as freed, in its place: the
    /// sources after it keep theirs.
    fn tombstone(slots: &mut Arena<Slot>, subscriber: Subscriber, source: Node) {
        let Some(entry) = slots
            .get_mut(subscriber.node.0)
            .and_then(|slot| slot.sources.get_mut(subscriber.at as usize))
        else {
            return;
        };
        debug_assert_eq!(
            entry.map(|edge| edge.node),
            Some(source),
            "an edge out of step"
        );
        *entry = None;
    }

    /// The effects that `written` reaches, directly or through memos, each with its creation order.
    pub fn reached_effects(&self, written: impl IntoIterator<Item = Node>) -> Vec<(u64, Node)> {
        let slots = self.slots.borrow();
        let mut to_visit: Vec<Node> = written.into_iter().collect();
        let mut visited: HashSet<Node> = to_visit.iter().copied().collect();
        let mut reached = Vec::new();
        while let Some(node) = to_visit.pop() {
            let Some(slot) = slots.get(node.0) else {
                continue;
            };
            for Subscriber {
                node: subscriber, ..
            } in &slot.subscribers
            {
                match slots.get(subscriber.0).map(|slot| &slot.kind) {
                    Some(Kind::Observer(observer)) => match observer.seq() {
                        Some(seq) => reached.push((seq, *subscriber)),
                        None => {
                            if visited.insert(*subscriber) {
                                to_visit.push(*subscriber);
                            }
                        }
                    },
                    Some(Kind::Signal { .. }) | None => {}
                }
            }
        }
        reached
    }

    /// Checks that each live source edge of every node and the subscriber entry it points at hold
    /// each other's positions, that no edge reaches a node that is gone, and that a signal, which
    /// only a link gives a source, holds at most one entry.
    #[cfg(test)]
    pub fn assert_edges_indexed(&self) {
        let slots = self.slots.borrow();
        for id in slots.ids() {
            let node = Node(id);
            let slot = slots.get(id).expect("an id of an occupied slot");
            if matches!(slot.kind, Kind::Signal { .. }) {
                assert!(slot.sources.len() <= 1, "a signal holds one source at most");
            }
            for (at, entry) in slot.sources.iter().enumerate() {
                let Some(edge) = entry else { continue };
                let source = slots.get(edge.node.0).expect("a source is alive");
                assert_eq!(
                    source.subscribers[edge.at as usize],
                    Subscriber {
                        node,
                        at: position(at)
                    }
                );
            }
            for (at, subscriber) in slot.subscribers.iter().enumerate() {
                let reader = slots.get(subscriber.node.0).expect("a subscriber is alive");
                assert_eq!(
                    reader.sources[subscriber.at as usize],
                    Some(Edge {
                        node,
                        at: position(at)
                    }),
                    "a subscriber has no edge"
                );
            }
        }
    }

    #[cfg(test)]
    pub fn subscriber_count(&self, node: Node) -> usize {
        self.slots
            .borrow()
            .get(node.0)
            .map_or(0, |slot| slot.subscribers.len())
    }

    /// How many subscriber entries the list of `node` has room for.
    #[cfg(test)]
    pub fn subscriber_capacity(&self, node: Node) -> usize {
        self.slots
            .borrow()
            .get(node.0)
            .map_or(0, |slot| slot.subscribers.capacity())
    }

    fn alloc(&self, kind: Kind) -> Node {
        Node(self.slots.borrow_mut().alloc(Slot {
            kind,
            sources: Vec::new(),
            subscribers: Vec::new(),
            owner: None,
        }))
    }

    fn alloc_observer(&self, job: Job, run: Rc<dyn Fn(Node)>, scope: ScopeId) -> Node {
        self.alloc(Kind::Observer(Observer {
            job,
            run,
            dirty: true,
            verified: 0,
            running: false,
            scope,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reactive::runtime::scope_store::ScopeStore;
    use pretty_assertions::assert_eq;
    use static_assertions::const_assert_eq;

    const_assert_eq!(std::mem::size_of::<Edge>(), 12);
    const_assert_eq!(std::mem::size_of::<Option<Edge>>(), 12);
    const_assert_eq!(std::mem::size_of::<Subscriber>(), 12);

    /// A signal and two observers to wire together, in their own arena.
    fn nodes() -> (Nodes, Node, Node, Node) {
        let nodes = Nodes::new();
        let scope = ScopeStore::new().alloc(None);
        let signal = nodes.alloc_signal(0).into();
        let observer = || nodes.alloc_effect(|| {}, scope);
        let (first, second) = (observer(), observer());
        (nodes, signal, first, second)
    }

    fn sources(nodes: &Nodes, node: Node) -> Vec<Node> {
        (0..)
            .map_while(|index| nodes.source_at(node, index))
            .flatten()
            .collect()
    }

    // Adding the same edge twice keeps a single entry on each side.
    #[test]
    fn add_edge_ignores_duplicates() {
        let (nodes, signal, reader, _) = nodes();

        nodes.add_edge(signal, reader);
        nodes.add_edge(signal, reader);

        assert_eq!(
            (nodes.subscriber_count(signal), sources(&nodes, reader)),
            (1, vec![signal])
        );
    }

    // A source read by one reader holds room for that one entry, not a list of four; a second
    // reader brings the usual growth, which is past two, so a list sized exactly on every push
    // fails here.
    #[test]
    fn a_source_with_one_reader_holds_room_for_one_subscriber() {
        let (nodes, signal, first, second) = nodes();
        assert_eq!(nodes.subscriber_capacity(signal), 0);

        nodes.add_edge(signal, first);
        assert_eq!(nodes.subscriber_capacity(signal), 1);

        nodes.add_edge(signal, second);
        assert!(nodes.subscriber_capacity(signal) > 2);
    }

    // An edge whose source is already gone cuts nothing, and the reader's list stays as it was.
    #[test]
    fn cutting_an_edge_of_a_gone_source_changes_nothing() {
        let (nodes, signal, first, second) = nodes();
        nodes.add_edge(signal, first);
        nodes.add_edge(signal, second);
        let edge = Edge {
            node: signal,
            at: 0,
        };
        drop(nodes.remove(signal));

        Nodes::cut_subscriber(&mut nodes.slots.borrow_mut(), edge, first);

        assert_eq!(nodes.raw_source_count(first), 1);
        assert_eq!(sources(&nodes, first), []);
    }

    // Clearing a node's sources removes it from each source's subscribers.
    #[test]
    fn clear_sources_cuts_both_directions() {
        let (nodes, signal, first, second) = nodes();
        nodes.add_edge(signal, first);
        nodes.add_edge(signal, second);

        nodes.clear_sources(first);

        assert_eq!(
            (nodes.subscriber_count(signal), sources(&nodes, first)),
            (1, vec![])
        );
        assert_eq!(sources(&nodes, second), [signal]);
    }

    // Removing a node cuts its edges on both sides: its sources forget it, and so do its
    // subscribers.
    #[test]
    fn remove_cuts_every_edge_of_the_node() {
        let (nodes, signal, middle, reader) = nodes();
        nodes.add_edge(signal, middle);
        nodes.add_edge(middle, reader);

        drop(nodes.remove(middle));

        assert_eq!(
            (nodes.subscriber_count(signal), sources(&nodes, reader)),
            (0, vec![])
        );
        assert!(!nodes.contains(middle));
    }

    // A reader removed while it runs records no more reads, so no live node lists a dead one.
    #[test]
    fn a_removed_reader_records_nothing() {
        let (nodes, signal, reader, _) = nodes();

        drop(nodes.remove(reader));
        nodes.add_edge(signal, reader);

        assert_eq!(nodes.subscriber_count(signal), 0);
    }
}
