//! Properties: reactive values that several sources can write at once, ranked by precedence.
//!
//! An animation, app code, a binding, a style, inheritance and a default can all hold a value for
//! the same [`Property`]. Each writes its own [`Precedence`] level, and the highest level holding a
//! value wins. When a source stops having an opinion it clears its level, and the next one shows
//! through.
//!
//! ```
//! use artic_core::property::{Affects, Inheritance, Precedence, Property, PropertyKey};
//! use artic_core::reactive::{effect, flush_effects};
//! use std::cell::Cell;
//! use std::rc::Rc;
//!
//! static BACKGROUND: PropertyKey<&str> =
//!     PropertyKey::new("Background", Affects::RENDER, Inheritance::None);
//!
//! let background = Property::new(&BACKGROUND, "white");
//! let painted = Rc::new(Cell::new(""));
//! let painted_in_effect = Rc::clone(&painted);
//! effect(move || painted_in_effect.set(background.get()));
//!
//! background.set_at(Precedence::StyleSetter, "blue");
//! background.set_at(Precedence::Animation, "lightblue"); // hover starts
//! flush_effects();
//! assert_eq!(painted.get(), "lightblue");
//!
//! background.clear(Precedence::Animation); // hover ends
//! flush_effects();
//! assert_eq!(painted.get(), "blue");
//! ```
//!
//! # Keys and metadata
//!
//! Every property is created with a [`PropertyKey`]: a `static` per property kind that names it,
//! says which frame stages a change [`Affects`], and says how it inherits ([`Inheritance`]).
//! Properties on different node types are the same kind when they share the key.
//!
//! Once a node is in a [`UiTree`](crate::tree::UiTree), a change to the effective value of
//! one of its properties adds the key's stages to the node's dirty flags right away. A write that
//! readers can't see marks nothing.
//!
//! # Inheritance
//!
//! A property whose key inherits follows the nearest ancestor along
//! [`UiTree::inheritance_parent`](crate::tree::UiTree::inheritance_parent) that has a property of
//! the same kind. Under [`Inheritance::Replace`] it takes that ancestor's value when nothing above
//! the [`Precedence::Inherited`] level is set. Under [`Inheritance::Combine`] its effective value
//! is the key's function of its own value and the ancestor's, such as [`inherit::and`], so a
//! disabled panel disables a child that enables itself; [`own`](Property::own) reads the child's
//! own value. The link is to that ancestor's property rather than a copy, so the inherited value is
//! never stale, and a change on the ancestor marks the nodes that depend on it dirty. The tree sets
//! the link when a node moves in the logical tree or gains or loses a template bridge; no other
//! visual link plays a part.
//!
//! A property has two owners: the [`Scope`](crate::reactive::Scope) that was active when it was
//! created, and the node it ends up on. Whichever lets go first disposes it: disposing the scope,
//! or the tree [freeing](crate::tree::UiTree::free) the node. A copy kept past that panics when
//! read, and so does reading it through the node, so dispose a scope only once the nodes built in
//! it have left the tree. Attached values are created by the tree and belong to their node alone.
//! Dropping the tree disposes what its nodes still hold.

mod affects;
mod any;
mod attached;
pub mod inherit;
mod key;
mod levels;
mod parse_enum_error;
mod shared;
mod state;

use crate::reactive::{Change, Signal, link_signal};
pub use affects::Affects;
pub(crate) use any::{AnyProperty, Erased, KeyId};
pub use any::{PropertyView, PropertyVisitor};
pub use attached::AttachedKey;
pub use key::{Inheritance, PropertyKey};
use levels::Levels;
pub use parse_enum_error::ParseEnumError;
pub use shared::SharedKey;
use state::PropertyState;

/// Who supplied a property's value, from lowest to highest priority.
///
/// The ordering follows priority, so a higher level compares greater:
/// `Animation` > `Local` > `Binding` > `StyleSetter` > `TypeValue` > `Inherited` > `Default`.
///
/// # Examples
///
/// ```
/// use artic_core::property::Precedence;
///
/// assert!(Precedence::Animation > Precedence::Local);
/// assert!(Precedence::StyleSetter > Precedence::Default);
/// ```
#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum Precedence {
    /// The value a property has when no other level is set.
    Default,
    /// The value of the same kind of property on the nearest ancestor along
    /// [`UiTree::inheritance_parent`](crate::tree::UiTree::inheritance_parent) that has one. The
    /// tree sets this level; [`Property::set_at`] and [`Property::clear`] refuse it.
    Inherited,
    /// A value a type gives its own instances over what they inherit, such as the weight `Bold`
    /// gives the text inside it. A style, a binding or a local value still wins over it.
    TypeValue,
    /// A value set by a matching style.
    StyleSetter,
    /// A value written by a data binding.
    Binding,
    /// A value set directly: by a UI language, or with `set` in code.
    Local,
    /// A value written by a running animation.
    Animation,
}

/// A reactive value that several sources can write at once, each at its own [`Precedence`] level.
///
/// Every level holds its own value, or none; the `Inherited` level instead follows the same kind of
/// property on an ancestor along
/// [`UiTree::inheritance_parent`](crate::tree::UiTree::inheritance_parent), which the tree sets.
/// The property's *effective* value comes from the highest level that holds one; `Default` always
/// does. Writing a level only replaces that level's value, and [`clear`](Property::clear) empties
/// it so the next level down shows through. A style that stops matching or an animation that ends
/// clears its level, and nobody has to remember what the value was before.
///
/// Reading the property through [`get`](Property::get) or [`with`](Property::with) subscribes the
/// running observer. Readers are marked dirty only when what they can see changes: the effective
/// value or the level it comes from. A write to a level below the winning one wakes nobody.
///
/// `Property<T>` is a `Copy` handle, like [`Signal`], and is neither `Send` nor `Sync`. Two handles
/// compare equal when they refer to the same property. It's disposed with the
/// [`Scope`](crate::reactive::Scope) that was active when it was created, or with its node when the
/// tree frees it, whichever comes first.
///
/// # Examples
///
/// ```
/// use artic_core::property::{Affects, Inheritance, Precedence, Property, PropertyKey};
///
/// static WIDTH: PropertyKey<f64> = PropertyKey::new("Width", Affects::LAYOUT, Inheritance::None);
///
/// let width = Property::new(&WIDTH, 0.0);
/// width.set_at(Precedence::StyleSetter, 50.0);
/// width.set(100.0); // the Local level
/// assert_eq!(width.get(), 100.0);
///
/// width.clear(Precedence::Local);
/// assert_eq!(width.get(), 50.0);
/// ```
#[derive(Debug)]
pub struct Property<T>(Signal<PropertyState<T>>)
where
    T: 'static;

impl<T> Clone for Property<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Property<T> {}

/// Two handles are equal when they refer to the same property, whatever its value.
impl<T> PartialEq for Property<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<T> Eq for Property<T> {}

impl<T> Property<T> {
    /// Reads the effective value without subscribing to this property or its ancestors.
    pub(crate) fn with_untracked<TResult>(&self, read: impl FnOnce(&T) -> TResult) -> TResult {
        self.0
            .with_untracked(|state| state.levels.with_effective_untracked(read))
    }
}

impl<T> Property<T>
where
    T: PartialEq,
{
    /// Creates a property of the kind `key` whose `Default` level holds `default` and whose other
    /// levels are empty.
    #[track_caller]
    pub fn new(key: &'static PropertyKey<T>, default: T) -> Property<T> {
        Property(Signal::new(PropertyState::new(key, default)))
    }

    /// Creates a property no scope owns, for the tree, which disposes it with its node.
    #[track_caller]
    pub(crate) fn new_unowned(key: &'static PropertyKey<T>, default: T) -> Property<T> {
        Property(Signal::new_unowned(PropertyState::new(key, default)))
    }

    /// Returns the key that identifies this property's kind and holds its metadata.
    ///
    /// The key never changes, so reading it doesn't subscribe the running observer.
    pub fn key(&self) -> &'static PropertyKey<T> {
        self.0.with_untracked(PropertyState::key)
    }

    /// Calls `function` with a reference to the effective value and returns its result.
    ///
    /// Use this instead of [`get`](Property::get) to read a value that isn't `Clone`, or part of
    /// one, without cloning it.
    pub fn with<TResult>(&self, function: impl FnOnce(&T) -> TResult) -> TResult {
        self.0.with(|state| state.levels.with_effective(function))
    }

    /// Calls `function` with a reference to the property's own value: its highest set level, or its
    /// default, without what it inherits. Under [`Inheritance::Combine`] that is what the property
    /// asks for before its ancestors have their say.
    pub fn with_own<TResult>(&self, function: impl FnOnce(&T) -> TResult) -> TResult {
        self.0.with(|state| state.levels.with_own(function))
    }

    /// Returns the level that supplies the effective value.
    ///
    /// Like [`get`](Property::get), this subscribes the running observer. Clearing the winning
    /// level changes the source even when the next level holds an equal value, and readers are
    /// marked dirty then too. Under [`Inheritance::Combine`] it names the property's own level: the
    /// ancestor's part isn't a level, so a `Local` source can still read `false` under a disabled
    /// ancestor.
    ///
    /// # Examples
    ///
    /// ```
    /// use artic_core::property::{Affects, Inheritance, Precedence, Property, PropertyKey};
    ///
    /// static WIDTH: PropertyKey<f64> =
    ///     PropertyKey::new("Width", Affects::LAYOUT, Inheritance::None);
    ///
    /// let width = Property::new(&WIDTH, 0.0);
    /// assert_eq!(width.effective_source(), Precedence::Default);
    ///
    /// width.set_at(Precedence::Binding, 80.0);
    /// assert_eq!(width.effective_source(), Precedence::Binding);
    /// ```
    pub fn effective_source(&self) -> Precedence {
        self.0.with(|state| state.levels.effective_source())
    }

    /// Sets the `Local` level, the level for values set in code or by a UI language.
    pub fn set(&self, value: T) {
        self.set_at(Precedence::Local, value);
    }

    /// Sets the `Default` level: the value the property has while no other level holds one. A
    /// control uses it in `OverrideDefaults::override_defaults` to change a default it doesn't
    /// declare.
    pub fn set_default(&self, value: T) {
        self.set_at(Precedence::Default, value);
    }

    /// Sets `level` to `value`.
    ///
    /// If a higher level holds a value, the effective value doesn't change and readers aren't
    /// marked dirty; `value` shows once the levels above it are cleared. Setting a level to the
    /// value it already holds does nothing.
    ///
    /// # Panics
    ///
    /// Panics if `level` is [`Precedence::Inherited`]: that level follows the logical tree, and the
    /// tree sets it.
    pub fn set_at(&self, level: Precedence, value: T) {
        assert_ne!(
            level,
            Precedence::Inherited,
            "the Inherited level follows the logical tree"
        );
        self.edit(|levels| levels.set(level, value));
    }

    /// Empties `level`, so the next level down that holds a value becomes effective.
    ///
    /// Clearing a level that holds nothing does nothing.
    ///
    /// # Panics
    ///
    /// Panics if `level` is [`Precedence::Default`], because a property always has a default value,
    /// or [`Precedence::Inherited`], because the tree sets that level.
    pub fn clear(&self, level: Precedence) {
        assert_ne!(
            level,
            Precedence::Default,
            "the Default level can't be cleared"
        );
        assert_ne!(
            level,
            Precedence::Inherited,
            "the Inherited level follows the logical tree"
        );
        self.edit(|levels| levels.clear(level));
    }

    /// Frees the property's reactive state, as the tree does when it frees the property's node. A
    /// handle kept past that panics when read. A property already disposed, by its scope or an
    /// earlier call, is left as it is.
    fn dispose(self) {
        if self.0.is_alive() {
            self.0.dispose();
        }
    }

    /// Makes the `Inherited` level follow `source`, or no property. While `source` supplies the
    /// effective value, the property's signal is linked to it, so a change further up reaches the
    /// property's sink.
    fn follow(&self, source: Option<Property<T>>) {
        if self.0.with_untracked(|state| state.levels.inherited()) != source {
            self.edit(|levels| levels.set_inherited(source));
        }
    }

    /// Applies `edit` to the levels, which says whether readers can see the change, then links the
    /// property's signal again if the source its effective value comes from changed. The write's
    /// sinks are called before the link changes: they are this property's and those linked below
    /// it, which the new link doesn't change.
    fn edit(&self, edit: impl FnOnce(&mut Levels<T>) -> Change) {
        let mut relink = None;
        self.0.update_with(|state| {
            let source = state.levels.read_source();
            let change = edit(&mut state.levels);
            let now = state.levels.read_source();
            if now != source {
                relink = Some(now);
            }
            change
        });
        if let Some(source) = relink {
            link_signal(self.0.id(), source.map(|source| source.0.id()));
        }
    }
}

impl<T> Property<T>
where
    T: PartialEq + Clone,
{
    /// Returns a clone of the effective value.
    ///
    /// To read without cloning, use [`with`](Property::with).
    pub fn get(&self) -> T {
        self.with(T::clone)
    }

    /// Returns a clone of the property's own value, without what it inherits.
    ///
    /// To read without cloning, use [`with_own`](Property::with_own).
    pub fn own(&self) -> T {
        self.with_own(T::clone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::property::AnyProperty;
    use crate::reactive::{Scope, effect, flush_effects, has_sink};
    use pretty_assertions::assert_eq;
    use static_assertions::{assert_impl_all, assert_not_impl_any};
    use std::cell::Cell;
    use std::rc::Rc;

    assert_not_impl_any!(Property<i32>: Send, Sync);
    assert_impl_all!(Property<String>: Copy);

    static TEST: PropertyKey<i32> = PropertyKey::new("Test", Affects::LAYOUT, Inheritance::None);

    /// Every level, lowest first.
    const LEVELS: [Precedence; 7] = [
        Precedence::Default,
        Precedence::Inherited,
        Precedence::TypeValue,
        Precedence::StyleSetter,
        Precedence::Binding,
        Precedence::Local,
        Precedence::Animation,
    ];

    /// Puts `value` at `level` of `property`. The Inherited level gets it from a new property to
    /// follow, because only the tree sets that level directly.
    fn put(property: Property<i32>, level: Precedence, value: i32) {
        if level == Precedence::Inherited {
            property.follow(Some(Property::new(&TEST, value)));
        } else {
            property.set_at(level, value);
        }
    }

    /// Gives `property` a sink, as the tree gives each property it lists, and returns how often
    /// it's marked.
    fn watch<T: PartialEq + std::fmt::Debug + 'static>(property: Property<T>) -> Rc<Cell<u32>> {
        let marks = Rc::new(Cell::new(0));
        let counted = Rc::clone(&marks);
        AnyProperty::new(&property).sink(move || counted.set(counted.get() + 1));
        marks
    }

    /// Empties `level` of `property`, unfollowing for the Inherited level.
    fn take(property: Property<i32>, level: Precedence) {
        if level == Precedence::Inherited {
            property.follow(None);
        } else {
            property.clear(level);
        }
    }

    // Sorting the levels puts them in priority order, lowest first.
    #[test]
    fn precedence_orders_levels_by_priority() {
        let mut levels = [
            Precedence::Local,
            Precedence::Default,
            Precedence::Animation,
            Precedence::StyleSetter,
            Precedence::Inherited,
            Precedence::TypeValue,
            Precedence::Binding,
        ];

        levels.sort();

        assert_eq!(
            levels,
            [
                Precedence::Default,
                Precedence::Inherited,
                Precedence::TypeValue,
                Precedence::StyleSetter,
                Precedence::Binding,
                Precedence::Local,
                Precedence::Animation,
            ]
        );
    }

    // For each pair of adjacent levels, the higher one's value wins over the lower one's.
    #[test]
    fn higher_level_overrides_lower() {
        for pair in LEVELS.windows(2) {
            let (lower, higher) = (pair[0], pair[1]);
            let property = Property::new(&TEST, -1);

            put(property, lower, 1);
            put(property, higher, 2);

            assert_eq!(property.get(), 2, "{higher:?} over {lower:?}");
        }
    }

    // Clearing the winning level reveals the next level down that holds a value, skipping empty
    // ones.
    #[test]
    fn clear_reverts_to_next_level() {
        let property = Property::new(&TEST, 0);
        property.set_at(Precedence::StyleSetter, 50);
        property.set_at(Precedence::Animation, 200);

        property.clear(Precedence::Animation);
        assert_eq!(property.get(), 50);

        property.clear(Precedence::StyleSetter);
        assert_eq!(property.get(), 0);
    }

    static ENABLED: PropertyKey<bool> = PropertyKey::new(
        "Enabled",
        Affects::RENDER,
        Inheritance::Combine(inherit::and),
    );

    // A combining property ANDs its own value with its source's: a source's false wins over any
    // own true, and a source's true leaves the own value.
    #[test]
    fn combine_ands_own_with_source() {
        let source = Property::new(&ENABLED, true);
        let property = Property::new(&ENABLED, true);
        property.follow(Some(source));
        property.set(true);

        source.set(false);
        assert!(!property.get());
        source.set(true);
        assert!(property.get());
        property.set(false);
        assert!(!property.get());
    }

    // A combining property's default still counts while it follows a source.
    #[test]
    fn combine_default_is_visible_under_a_source() {
        let source = Property::new(&ENABLED, true);
        let property = Property::new(&ENABLED, true);
        property.follow(Some(source));

        property.set_default(false);

        assert!(!property.get());
    }

    // own reads the property's levels and default, without what it inherits.
    #[test]
    fn own_ignores_the_source() {
        let source = Property::new(&ENABLED, false);
        let property = Property::new(&ENABLED, true);
        property.follow(Some(source));

        assert_eq!((property.get(), property.own()), (false, true));
    }

    // A value set as the default shows only while no other level holds one.
    #[test]
    fn set_default_loses_to_every_other_level() {
        for level in &LEVELS[1..] {
            let property = Property::new(&TEST, 0);

            property.set_default(5);
            assert_eq!(property.get(), 5);
            put(property, *level, 9);

            assert_eq!(property.get(), 9, "{level:?} over the default");
        }
    }

    // An effect reading the property reruns once per change of the effective value, and not for a
    // write to a level below the winning one.
    #[test]
    fn effect_on_property_runs_once_per_effective_change() {
        let width = Property::new(&TEST, 0);
        let runs = Rc::new(Cell::new(0));
        let runs_in_effect = Rc::clone(&runs);
        effect(move || {
            runs_in_effect.set(runs_in_effect.get() + 1);
            width.get();
        });

        width.set(100);
        flush_effects();
        assert_eq!(runs.get(), 2, "set at Local changes the effective value");

        width.set_at(Precedence::StyleSetter, 50);
        flush_effects();
        assert_eq!(
            runs.get(),
            2,
            "Local still wins, so nothing visible changed"
        );

        width.clear(Precedence::Local);
        flush_effects();
        assert_eq!(runs.get(), 3, "the style value shows through");
        assert_eq!(width.get(), 50);
    }

    // Setting a level to the value it already holds doesn't rerun readers.
    #[test]
    fn setting_the_same_value_does_not_rerun_readers() {
        let width = Property::new(&TEST, 0);
        width.set(10);
        let runs = Rc::new(Cell::new(0));
        let runs_in_effect = Rc::clone(&runs);
        effect(move || {
            runs_in_effect.set(runs_in_effect.get() + 1);
            width.get();
        });

        width.set(10);
        flush_effects();

        assert_eq!(runs.get(), 1, "only the run on creation");
    }

    // Clearing the Default level panics: a property always has a default value.
    #[test]
    #[should_panic(expected = "the Default level can't be cleared")]
    fn clear_default_is_rejected() {
        Property::new(&TEST, 0).clear(Precedence::Default);
    }

    // `effective_source` names the highest level that holds a value, following sets and clears.
    #[test]
    fn effective_source_reports_level() {
        let property = Property::new(&TEST, 0);
        assert_eq!(property.effective_source(), Precedence::Default);

        for level in &LEVELS[1..] {
            put(property, *level, 1);
            assert_eq!(property.effective_source(), *level);
        }
        for pair in LEVELS.windows(2).rev() {
            take(property, pair[1]);
            assert_eq!(property.effective_source(), pair[0]);
        }
    }

    // Clearing the winning level wakes a reader of `effective_source` even when the level below
    // holds an equal value, because the source changed.
    #[test]
    fn falling_back_to_an_equal_value_still_updates_the_source() {
        let width = Property::new(&TEST, 0);
        width.set_at(Precedence::StyleSetter, 10);
        width.set(10);
        let seen = Rc::new(Cell::new(Precedence::Default));
        let seen_in_effect = Rc::clone(&seen);
        effect(move || seen_in_effect.set(width.effective_source()));

        width.clear(Precedence::Local);
        flush_effects();

        assert_eq!(seen.get(), Precedence::StyleSetter);
        assert_eq!(width.get(), 10);
    }

    // A property reports the key it was created with: the same static, so the same address.
    #[test]
    fn property_reports_its_key() {
        let property = Property::new(&TEST, 0);

        assert!(std::ptr::eq(property.key(), &TEST));
        assert_eq!(property.key().affects(), Affects::LAYOUT);
        assert!(!property.key().inherits());
    }

    // Combining `Affects` values keeps every stage, and `contains` checks each one.
    #[test]
    fn affects_combines_stages() {
        let mut affects = Affects::NONE;
        affects |= Affects::RENDER;

        assert!(affects.contains(Affects::RENDER));
        assert!(!affects.contains(Affects::LAYOUT));
        assert!((affects | Affects::LAYOUT).contains(Affects::LAYOUT | Affects::RENDER));
        assert!(Affects::NONE.is_empty() && !affects.is_empty());
    }

    // Inheritance

    // A property following another reads its effective value through the link, so a change to the
    // source shows at once, with no flush.
    #[test]
    fn inherited_level_reads_through_the_link() {
        let parent = Property::new(&TEST, 0);
        let child = Property::new(&TEST, 0);
        parent.set(20);

        child.follow(Some(parent));
        assert_eq!(child.get(), 20);
        assert_eq!(child.effective_source(), Precedence::Inherited);

        parent.set(24);
        assert_eq!(child.get(), 24);
    }

    // A value set above the Inherited level wins over the followed property.
    #[test]
    fn local_value_wins_over_the_link() {
        let parent = Property::new(&TEST, 20);
        let child = Property::new(&TEST, 0);
        child.follow(Some(parent));

        child.set(12);
        parent.set(30);

        assert_eq!(child.get(), 12);
    }

    // A type's own value wins over the followed property, and a style still wins over it.
    #[test]
    fn type_value_wins_over_the_link_and_loses_to_a_style() {
        let parent = Property::new(&TEST, 20);
        let child = Property::new(&TEST, 0);
        child.follow(Some(parent));

        child.set_at(Precedence::TypeValue, 700);
        assert_eq!(
            (child.get(), child.effective_source()),
            (700, Precedence::TypeValue)
        );

        child.set_at(Precedence::StyleSetter, 300);
        assert_eq!(child.get(), 300);
    }

    // An effect reading a following property reruns when the followed property changes.
    #[test]
    fn effect_on_follower_reruns_when_the_source_changes() {
        let parent = Property::new(&TEST, 20);
        let child = Property::new(&TEST, 0);
        child.follow(Some(parent));
        let seen = Rc::new(Cell::new(0));
        let seen_in_effect = Rc::clone(&seen);
        effect(move || seen_in_effect.set(child.get()));

        parent.set(24);
        flush_effects();

        assert_eq!(seen.get(), 24);
    }

    // A follower whose own value wins doesn't read its source, so its readers don't rerun when the
    // source changes.
    #[test]
    fn own_value_does_not_subscribe_to_the_source() {
        let parent = Property::new(&TEST, 20);
        let child = Property::new(&TEST, 0);
        child.follow(Some(parent));
        child.set(5);
        let runs = Rc::new(Cell::new(0));
        let runs_in_effect = Rc::clone(&runs);
        effect(move || {
            runs_in_effect.set(runs_in_effect.get() + 1);
            let _ = child.get();
        });
        flush_effects();

        parent.set(24);
        flush_effects();

        assert_eq!((child.get(), runs.get()), (5, 1));
    }

    // A visible change reaches the sinks of the followers that inherit it, through every level of
    // followers, and stops at a follower with its own value.
    #[test]
    fn a_visible_change_reaches_the_sinks_of_inheriting_followers() {
        let [root, middle, leaf, blocked] = [(); 4].map(|_| Property::new(&TEST, 0));
        let watched = [middle, leaf, blocked].map(watch);
        middle.follow(Some(root));
        leaf.follow(Some(middle));
        blocked.follow(Some(middle));
        blocked.set(5);
        let before = watched.each_ref().map(|marks| marks.get());

        root.set(1);

        let after = watched.each_ref().map(|marks| marks.get());
        assert_eq!(
            [
                after[0] - before[0],
                after[1] - before[1],
                after[2] - before[2]
            ],
            [1, 1, 0]
        );
    }

    // A follower its scope disposed takes its sink with it: a change to the source marks nothing.
    #[test]
    fn a_follower_its_scope_disposed_is_not_marked() {
        let parent = Property::new_unowned(&TEST, 0);
        let scope = Scope::new_root();
        let child = scope.run(|| Property::new(&TEST, 0));
        child.follow(Some(parent));
        let marks = watch(child);

        scope.dispose();
        parent.set(1);

        assert_eq!(
            (marks.get(), has_sink(AnyProperty::new(&child).id())),
            (0, false)
        );
        parent.dispose();
    }

    // Following another property moves the follower's sink to the new source.
    #[test]
    fn refollowing_moves_the_sink_to_the_new_source() {
        let [first, second, child] = [(); 3].map(|_| Property::new(&TEST, 0));
        let marks = watch(child);
        child.follow(Some(first));
        child.follow(Some(second));
        let before = marks.get();

        first.set(1);
        let after_first = marks.get();
        second.set(1);

        assert_eq!((after_first - before, marks.get() - before), (0, 1));
    }

    // Following the source a property already follows changes nothing, so its sink isn't marked.
    #[test]
    fn following_the_same_source_again_marks_nothing() {
        let [source, child] = [(); 2].map(|_| Property::new(&TEST, 0));
        let marks = watch(child);
        child.follow(Some(source));
        let followed = marks.get();

        child.follow(Some(source));

        assert_eq!((followed, marks.get()), (1, 1));
    }

    // A follower with its own value isn't marked by its source's changes, and is again once the
    // value is cleared.
    #[test]
    fn an_own_value_cuts_the_source_until_cleared() {
        let [source, child] = [(); 2].map(|_| Property::new(&TEST, 0));
        let marks = watch(child);
        child.follow(Some(source));
        child.set(5);
        let mut seen = Vec::new();

        source.set(1);
        seen.push(marks.get());
        child.clear(Precedence::Local);
        seen.push(marks.get());
        source.set(2);
        seen.push(marks.get());

        assert_eq!(seen, [2, 3, 4]);
    }

    // A combining follower hears its source whatever its own levels hold.
    #[test]
    fn a_combining_follower_always_hears_its_source() {
        let [source, child] = [(); 2].map(|_| Property::new(&ENABLED, true));
        let marks = watch(child);
        child.follow(Some(source));
        child.set(true);
        let before = marks.get();

        source.set(false);

        assert_eq!(marks.get() - before, 1);
    }

    // Writing the Inherited level directly panics: the tree sets it.
    #[test]
    #[should_panic(expected = "the Inherited level follows the logical tree")]
    fn set_at_inherited_is_rejected() {
        Property::new(&TEST, 0).set_at(Precedence::Inherited, 1);
    }

    // Starting or stopping to follow a source is a visible change while nothing above the Inherited
    // level is set: readers rerun and the node is marked dirty.
    #[test]
    fn following_or_unfollowing_a_source_is_visible() {
        let parent = Property::new(&TEST, 20);
        let child = Property::new(&TEST, 0);
        let marks = watch(child);
        let seen = Rc::new(Cell::new(-1));
        let seen_in_effect = Rc::clone(&seen);
        effect(move || seen_in_effect.set(child.get()));

        child.follow(Some(parent));
        flush_effects();
        assert_eq!((seen.get(), marks.get()), (20, 1));

        child.follow(None);
        flush_effects();
        assert_eq!((seen.get(), marks.get()), (0, 2));
    }
}
