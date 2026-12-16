//! Turning XAML text into the infoset.

mod builder;
mod errors;
mod markup;
mod namespace;
#[cfg(test)]
mod tests;
mod text;
mod unsupported;
mod whitespace;

use crate::Limits;
use crate::infoset::{Member, MemberKey, XamlDocument, XamlNamespace};
use artic_diagnostics::{Diagnostic, Diagnostics, SourceId, SourceMap, Span};
use builder::Builder;
use errors::Errors;
use std::collections::{HashMap, hash_map::Entry};

/// Parses the XAML file `file` of `sources` into its infoset.
///
/// # Errors
///
/// Returns every problem found: malformed XML stops parsing at the first error, while misplaced
/// attributes and elements are all collected before returning.
///
/// # Examples
///
/// ```
/// use artic_diagnostics::SourceMap;
/// use artic_xaml::infoset::{MemberKey, XamlNode};
/// use artic_xaml::parse;
///
/// let mut sources = SourceMap::new();
/// let file = sources.add(
///     "view.xaml",
///     r#"<Button xmlns="https://artic.rs/ui" Width="100">OK</Button>"#,
/// );
/// let document = parse(&sources, file).expect("valid XAML");
/// let XamlNode::Object { ty, members, .. } = &document.root else { unreachable!() };
/// assert_eq!(ty.name, "Button");
/// assert_eq!(members[0].key, MemberKey::Property("Width".to_owned()));
/// assert_eq!(members[1].key, MemberKey::Content);
/// ```
pub fn parse(sources: &SourceMap, file: SourceId) -> Result<XamlDocument, Diagnostics> {
    parse_with(sources, file, &Limits::default())
}

/// Parses one file using the caller's limits.
///
/// # Errors
///
/// Returns diagnostics for a file that exceeds a limit or contains invalid XAML.
pub fn parse_with(
    sources: &SourceMap,
    file: SourceId,
    limits: &Limits,
) -> Result<XamlDocument, Diagnostics> {
    Builder::new(file, sources.get(file), *limits).run()
}

/// Marks an error that was already recorded and stops the work in progress: the whole parse in the
/// builder, one attribute value in the markup extension parser.
#[must_use]
struct Fatal;

/// Members in source order, with the location of the first use of each name.
#[derive(Default)]
struct FirstSet {
    members: Vec<Member>,
    spans: HashMap<MemberName, Span>,
}

#[derive(PartialEq, Eq, Hash)]
enum MemberName {
    Property(String),
    Attached(XamlNamespace, String, String),
    Directive(&'static str),
    Content,
    Items,
}

impl FirstSet {
    fn insert(&mut self, member: Member, diagnostics: &mut Errors) {
        let name = match &member.key {
            MemberKey::Property(name) => MemberName::Property(name.clone()),
            MemberKey::Attached { owner, name } => {
                MemberName::Attached(owner.namespace.clone(), owner.name.clone(), name.clone())
            }
            MemberKey::Directive(directive) => MemberName::Directive(directive.name()),
            MemberKey::Content => MemberName::Content,
            MemberKey::Items => MemberName::Items,
        };
        match self.spans.entry(name) {
            Entry::Occupied(first) => diagnostics.report(
                Diagnostic::error(member.span, "this member is set twice on the same element")
                    .with_label("set again here")
                    .with_secondary(*first.get(), "first set here"),
            ),
            Entry::Vacant(first) => {
                first.insert(member.span);
                self.members.push(member);
            }
        }
    }
}

/// The namespace of a [`TypeRef`](crate::infoset::TypeRef) until the builder resolves it. It stays
/// only in documents with errors, which [`parse`] never returns.
fn unresolved() -> XamlNamespace {
    XamlNamespace::Uri(Default::default())
}
