//! [`LoadedView`]: what [`load()`](crate::load()) built, its root and its named nodes.

use crate::Names;
use artic_core::tree::NodeId;
use artic_registry::TypeInfo;

/// A view [`load()`](crate::load()) built in a tree: its root, the nodes its names find, and its
/// code type.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct LoadedView {
    /// The root element's node.
    pub root: NodeId,
    /// The node of each named element.
    pub names: Names,
    /// The descriptor of the view's code type, which was built at the root in the root element's
    /// place, or `None` for a view without one.
    pub code_type: Option<&'static TypeInfo>,
}

impl LoadedView {
    /// The view built at `root`, its names finding `names`, with the code type `code_type`.
    pub(crate) fn new(
        root: NodeId,
        names: Names,
        code_type: Option<&'static TypeInfo>,
    ) -> LoadedView {
        LoadedView {
            root,
            names,
            code_type,
        }
    }
}
