// A control template shares its factory across clones. Its property holds a template directly,
// but the loader and the compiler cannot write one from text.

use artic_core::property::Property;
use artic_core::tree::{Names, NodeId, UiTree};
use artic_macros::UiType;
use artic_registry::{ControlTemplate, PropertyInfo, TemplateError, TemplateInstance, UiType};
use std::error::Error;

#[derive(Debug, UiType)]
struct Chip {
    #[ui]
    template: Property<Option<ControlTemplate>>,
}

#[derive(Debug, UiType)]
struct Body;

fn body(tree: &mut UiTree, _parent: NodeId) -> TemplateInstance {
    let root = tree.alloc(Box::new(Body));
    TemplateInstance {
        root,
        names: Names::new(vec![("PART_Body".to_owned(), root)]),
    }
}

fn template_property() -> &'static PropertyInfo {
    Chip::TYPE_INFO
        .property("Template")
        .expect("Chip has a template property")
        .info
}

// A clone shares the same factory, but wrapping the same function twice makes two templates.
#[test]
fn a_template_equals_only_itself() {
    let template = ControlTemplate::new::<Chip>(body);

    assert_eq!(template, template.clone());
    assert_ne!(template, ControlTemplate::new::<Chip>(body));
    assert!(format!("{template:?}").contains(Chip::TYPE_INFO.rust_path));
}

// The factory receives the control once and returns the names for its own subtree.
#[test]
fn a_template_builds_its_root_and_names() {
    let mut tree = UiTree::new();
    let parent = tree.alloc(Box::new(Chip::new()));
    let template = ControlTemplate::new::<Chip>(move |tree, control| {
        assert_eq!(control, parent);
        body(tree, control)
    });

    let instance = template
        .instantiate(&mut tree, parent)
        .expect("the body builds");

    assert!(std::ptr::eq(template.target(), Chip::TYPE_INFO));
    assert_eq!(tree.len(), 2);
    assert!(tree.get_as::<Body>(instance.root).is_some());
    assert_eq!(instance.names.get("PART_Body"), Some(instance.root));
}

#[derive(Debug, thiserror::Error)]
#[error("missing body")]
struct MissingBody;

// A loader can recover the original cause without seeing its text twice.
#[test]
fn a_failing_factory_reports_its_error() {
    let mut tree = UiTree::new();
    let parent = tree.alloc(Box::new(Chip::new()));
    let template = ControlTemplate::fallible::<Chip>(|_, _| Err(TemplateError::new(MissingBody)));

    let error = template
        .instantiate(&mut tree, parent)
        .expect_err("the body is missing");

    assert!(error.source().expect("the cause").is::<MissingBody>());
    assert!(!error.to_string().contains(&MissingBody.to_string()));
}

// The derived property starts empty and accepts a template by identity.
#[test]
fn a_derived_property_holds_a_template() {
    let chip = Chip::new();
    let template = ControlTemplate::new::<Chip>(body);

    assert!(template_property().nullable);
    assert_eq!(chip.template.get(), None);
    chip.template.set(Some(template.clone()));
    assert_eq!(chip.template.get(), Some(template));
}

// Neither text nor a child node can stand in for the template.
#[cfg(feature = "access")]
#[test]
fn a_template_property_refuses_text() {
    use artic_core::property::Precedence;
    use artic_registry::ValueError;

    let mut tree = UiTree::new();
    let chip = tree.alloc(Box::new(Chip::new()));
    let child = tree.alloc(Box::new(Body));
    let access = template_property().access.expect("access enabled");

    assert!(matches!(
        (access.set_text)(&mut tree, chip, "body", Precedence::Local),
        Err(ValueError::WrongType { found: "text", .. })
    ));
    assert!(matches!(
        (access.set_node)(&mut tree, chip, child, Precedence::Local),
        Err(ValueError::WrongType {
            found: "an element",
            ..
        })
    ));
}

// The compiler names the template the property needs.
#[cfg(feature = "literals")]
#[test]
fn a_template_literal_refuses_text() {
    let write = template_property().literal.expect("literals enabled");
    let mut out = artic_registry::RustExpr::new();

    assert_eq!(
        write("body", &mut out),
        Err("this property takes a template, not text".to_owned())
    );
}
