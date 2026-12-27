//! A control template and the subtree it builds for one control.

use crate::{AsTemplate, RefusesObject, TypeInfo, UiType, Written};
use artic_core::tree::{Names, NodeId, UiTree};
use std::error::Error;
use std::fmt;
use std::rc::Rc;

type Factory = dyn Fn(&mut UiTree, NodeId) -> Result<TemplateInstance, TemplateError>;

/// A factory for the visual subtree of a control of a given type.
///
/// Clones share the same factory and compare equal. Creating another template from the same
/// function gives a distinct value.
#[derive(Clone)]
pub struct ControlTemplate {
    target: &'static TypeInfo,
    factory: Rc<Factory>,
}

impl ControlTemplate {
    /// Creates a template for controls of type `T`.
    ///
    /// On each call the factory builds a fresh subtree in `tree` and returns its root, linked to no
    /// parent, with its names. It receives the templated control as `parent` for reading only.
    /// When the template pass applies it, the factory runs in an owned build scope, so a write to
    /// any node it did not create panics, and so does returning a root or a name that is not a
    /// live node it created, or a name given twice. A node it created that is still live and
    /// neither the root nor reachable from it through child links of either tree also panics, and
    /// so does one whose owner chain does not reach the control: every node it creates belongs to
    /// the control, and a nested scope must be owned by a node it created.
    #[must_use]
    pub fn new<T: UiType>(
        factory: impl Fn(&mut UiTree, NodeId) -> TemplateInstance + 'static,
    ) -> Self {
        Self::fallible::<T>(move |tree, parent| Ok(factory(tree, parent)))
    }

    /// Creates a template for controls of type `T` from a factory that can fail, such as a
    /// runtime loader. The factory follows the same rules as in [`Self::new`].
    #[must_use]
    pub fn fallible<T: UiType>(
        factory: impl Fn(&mut UiTree, NodeId) -> Result<TemplateInstance, TemplateError> + 'static,
    ) -> Self {
        Self {
            target: T::TYPE_INFO,
            factory: Rc::new(factory),
        }
    }

    /// The type of control the template was made for.
    #[must_use]
    pub fn target(&self) -> &'static TypeInfo {
        self.target
    }

    /// Builds the subtree for `parent`. The caller checks the result and links the root.
    ///
    /// It runs the factory directly, with none of the template pass's guards: no owned build
    /// scope, no cleanup after a panic or an error, and no contract check. Apply templates through
    /// the pass; this call is for tests and benches that build one instance.
    ///
    /// # Errors
    ///
    /// Returns the factory's [`TemplateError`] if it could not build the subtree.
    pub fn instantiate(
        &self,
        tree: &mut UiTree,
        parent: NodeId,
    ) -> Result<TemplateInstance, TemplateError> {
        (self.factory)(tree, parent)
    }
}

impl PartialEq for ControlTemplate {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.factory, &other.factory)
    }
}

impl Eq for ControlTemplate {}

impl fmt::Debug for ControlTemplate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ControlTemplate")
            .field("target", &self.target.rust_path)
            .finish_non_exhaustive()
    }
}

impl Written for ControlTemplate {
    type As = AsTemplate;
    type FromObject = RefusesObject;
}

/// The subtree built for one control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateInstance {
    /// The root of the subtree, ready for the caller to link.
    pub root: NodeId,
    /// The names the template gave to nodes in this instance.
    pub names: Names,
}

/// A failure to build a control's template.
#[derive(Debug, thiserror::Error)]
#[error("the template could not be built")]
pub struct TemplateError {
    #[source]
    cause: Box<dyn Error + Send + Sync>,
}

impl TemplateError {
    /// Keeps the factory's error as the [source](Error::source) of the failure.
    #[must_use]
    pub fn new(cause: impl Into<Box<dyn Error + Send + Sync>>) -> Self {
        Self {
            cause: cause.into(),
        }
    }
}
