//! A value is staged only for a property or collection that accepts its type.

use super::{Check, CheckedContent, CheckedValue, Members, Parent, accepts, is_value, refusal};
use crate::document::{Content, Element, Member, PropertyValue};
use crate::field_name;
use artic_diagnostics::{Diagnostic, Span};
use artic_registry::{ContentInfo, PropertyInfo, TypeInfo, TypeKind, type_names};

impl Check<'_> {
    /// Checks the scalar or element the property takes, after the duplicate check.
    pub(super) fn property_value(
        &mut self,
        property: &PropertyInfo,
        value: &PropertyValue,
    ) -> Option<CheckedValue> {
        match value {
            PropertyValue::Value(value) => {
                if let Some(problem) = refusal(
                    value,
                    property.nullable,
                    property.name,
                    property.name,
                    property.value_type,
                    property.value_type_id,
                ) {
                    self.diagnostics.push(problem);
                    return None;
                }
                Some(CheckedValue::Value(value.clone()))
            }
            PropertyValue::Elements { elements, span } => self
                .object_value(property, elements, *span)
                .map(CheckedValue::Object),
        }
    }

    /// An element written where the property needs text.
    pub(super) fn text_only(&mut self, name: &str, span: Span) {
        self.diagnostics.push(Diagnostic::error(
            span,
            format!("`{name}` is set from text, not an element"),
        ));
    }

    /// A single accepted object takes precedence over an implicit collection of its items.
    fn object_value(
        &mut self,
        property: &PropertyInfo,
        elements: &[Element],
        span: Span,
    ) -> Option<usize> {
        let name = property.name;
        let Some(first) = elements.first() else {
            self.diagnostics
                .push(Diagnostic::error(span, format!("`{name}` needs a value")));
            return None;
        };
        let objects = (property.objects)();
        if objects.is_empty() {
            self.text_only(name, first.span);
            return None;
        }
        if elements.len() == 1 && takes_value(Some(objects), first) {
            return self.element(first, Parent::Value);
        }
        if let [wrapper] = objects
            && wrapper.kind == TypeKind::Value
            && wrapper.new.is_some()
            && let Some(ContentInfo::Collection {
                method: None,
                max,
                takes,
                ..
            }) = wrapper.content
        {
            let takes = takes();
            if let Some(direct) = elements.iter().find(|item| !takes_value(takes, item)) {
                if let Some(wrong) = elements
                    .iter()
                    .find(|item| !takes_value(takes, item) && !takes_value(Some(objects), item))
                {
                    self.wrong_value(name, Some(objects), wrong);
                    return None;
                }
                if !elements.iter().all(|item| takes_value(Some(objects), item)) {
                    self.wrong_value(wrapper.name, takes, direct);
                    return None;
                }
            } else {
                if let Some(max) = max
                    && elements.len() > max
                {
                    self.too_many(wrapper.name, max, elements[max].span);
                    return None;
                }
                let children = elements
                    .iter()
                    .map(|item| self.element(item, Parent::Value))
                    .collect::<Option<Vec<_>>>()?;
                return Some(self.synthesized(
                    wrapper,
                    span,
                    Members {
                        content: CheckedContent::Children(children),
                        ..Members::default()
                    },
                ));
            }
        }
        if let Some(wrong) = elements
            .iter()
            .find(|item| !takes_value(Some(objects), item))
        {
            self.wrong_value(name, Some(objects), wrong);
        } else {
            self.diagnostics.push(
                Diagnostic::error(elements[1].span, format!("`{name}` takes one value"))
                    .with_secondary(first.span, "first value here"),
            );
        }
        None
    }

    /// A collection keeps its accepted values in order, whether a node or a value owns it.
    pub(super) fn value_content(
        &mut self,
        info: &TypeInfo,
        takes: Option<&[&TypeInfo]>,
        max: Option<usize>,
        nodes: &[Content],
    ) -> CheckedContent {
        let mut children = Vec::new();
        for node in nodes {
            match node {
                Content::Text { text, span, .. } if !text.is_empty() => {
                    self.diagnostics.push(Diagnostic::error(
                        *span,
                        format!("`{}` takes no text content", info.name),
                    ));
                }
                Content::Text { .. } => {}
                Content::Unsupported(problem) => self.report(problem),
                Content::Element(item) if !takes_value(takes, item) => {
                    self.wrong_value(info.name, takes, item)
                }
                Content::Element(item) => {
                    let count = children.len() + 1;
                    if let Some(max) = max
                        && count > max
                    {
                        self.too_many(info.name, max, item.span);
                        break;
                    }
                    children.extend(self.element(item, Parent::Value));
                }
            }
        }
        if children.is_empty() {
            CheckedContent::None
        } else {
            CheckedContent::Children(children)
        }
    }

    /// Reports the first accepted item beyond the collection's limit.
    fn too_many(&mut self, owner: &str, max: usize, span: Span) {
        self.diagnostics.push(Diagnostic::error(
            span,
            format!("`{owner}` holds more than {max} items"),
        ));
    }

    /// Reports a misplaced item or the lookup failure that prevented checking its type.
    fn wrong_value(&mut self, name: &str, types: Option<&[&TypeInfo]>, item: &Element) {
        match &item.ty {
            Err(problem) => self.report(problem),
            Ok(ty) => {
                let expected = match types {
                    Some([]) => "no items".to_owned(),
                    Some(types) => type_names(types),
                    None => "values".to_owned(),
                };
                self.diagnostics.push(Diagnostic::error(
                    item.span,
                    format!("`{name}` takes {expected}, not `{}`", ty.info.name),
                ));
            }
        }
    }

    /// Handles members that only make sense on nodes, leaving ordinary properties, content
    /// and front end problems to the shared member walk.
    pub(super) fn value_member(&mut self, info: &TypeInfo, member: &Member) -> bool {
        let ty = info.name;
        let (span, message) = match member {
            Member::Name(Ok(name)) => (
                name.span,
                format!("a name identifies an element, but `{ty}` is a value"),
            ),
            Member::CodeType(Ok(code)) => {
                (code.span, format!("`{ty}` is a value: it has no code type"))
            }
            Member::FieldVisibility(Ok(field)) => {
                (field.span, format!("`{ty}` is a value: it has no field"))
            }
            Member::Attached { span, .. } => (
                *span,
                format!("`{ty}` is a value: it has no attached properties"),
            ),
            Member::Property { name, span, .. }
                if matches!(info.content, Some(ContentInfo::Collection { field, .. })
                    if field_name(name).as_deref() == Ok(field)) =>
            {
                (
                    *span,
                    format!("`{name}` is `{ty}`'s content: write its items inside the element"),
                )
            }
            _ => return false,
        };
        self.diagnostics.push(Diagnostic::error(span, message));
        true
    }
}

/// No node can become a property value, even for a collection with no type restriction.
fn takes_value(types: Option<&[&TypeInfo]>, item: &Element) -> bool {
    is_value(item) && item.ty.as_ref().is_ok_and(|ty| accepts(types, ty.info))
}
