//! Controls for tests in other crates. Outside the stable API.

use crate::{
    AccessCx, ControlTemplate, Element, HasState, RenderCx, TemplateInstance, TemplateState,
    Templated,
};
use artic_core::Object;
use artic_core::property::PropertyVisitor;
use artic_core::tree::{Names, NodeId, UiTree};
use artic_layout::geometry::{Rect, Size};
use artic_layout::{ArrangeCx, Layoutable, MeasureCx};
use artic_registry::{TypeInfo, UiType, is_a};
use artic_render::SceneBuilder;
use std::any::{Any, TypeId};

/// A control that measures and fills its box with its template's root.
#[derive(Debug, Default)]
pub struct TemplateHost {
    state: TemplateState,
}

impl TemplateHost {
    /// Uses `build` to create the visual child when the template pass runs.
    #[must_use]
    pub fn new(build: fn(&mut UiTree) -> NodeId) -> Self {
        let host = Self::default();
        host.template()
            .set(Some(ControlTemplate::new::<Self>(move |tree, _| {
                TemplateInstance {
                    root: build(tree),
                    names: Names::default(),
                }
            })));
        host
    }
}

impl UiType for TemplateHost {
    const TYPE_INFO: &'static TypeInfo = &TypeInfo::node(
        "TemplateHost",
        concat!(module_path!(), "::TemplateHost"),
        is_a::<Self>,
    );
}

impl Object for TemplateHost {
    fn visit_properties(&self, visitor: &mut PropertyVisitor<'_>) {
        visitor.visit(&self.state.template);
    }
}

impl HasState<TemplateState> for TemplateHost {
    fn state(&self) -> &TemplateState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut TemplateState {
        &mut self.state
    }
}

impl Layoutable for TemplateHost {
    fn measure(&self, cx: &mut MeasureCx<'_>, available: Size) -> Size {
        cx.measure_children(available)
    }

    fn arrange(&self, cx: &mut ArrangeCx<'_>, rect: Rect) {
        cx.arrange_children(Rect::from_size(rect.size()));
    }
}

impl Element for TemplateHost {
    fn render(&self, _cx: &mut RenderCx<'_>, _scene: &mut SceneBuilder) {}

    fn accessibility(&self, _cx: &AccessCx<'_>) -> accesskit::Node {
        accesskit::Node::new(accesskit::Role::GenericContainer)
    }

    fn state_dyn_mut(&mut self, state: TypeId) -> Option<&mut dyn Any> {
        if state == TypeId::of::<TemplateState>() {
            Some(self.state_mut())
        } else {
            None
        }
    }
}

crate::element_type!(TemplateHost);

#[cfg(test)]
mod tests {
    use super::*;
    use artic_layout::geometry::Size;

    // The host describes itself as a plain container.
    #[test]
    fn the_host_is_a_generic_container() {
        let mut tree = UiTree::new();
        let id = tree.alloc_typed(TemplateHost::default()).id();
        let host = tree.get_as::<TemplateHost>(id).unwrap();

        let node = host.accessibility(&AccessCx::new(&tree, id, Size::new(10.0, 10.0)));

        assert_eq!(node.role(), accesskit::Role::GenericContainer);
    }

    // The host offers its template state and no other.
    #[test]
    fn the_host_offers_only_its_template_state() {
        let mut host = TemplateHost::default();

        assert!(host.state_dyn_mut(TypeId::of::<TemplateState>()).is_some());
        assert!(host.state_dyn_mut(TypeId::of::<u8>()).is_none());
    }
}
