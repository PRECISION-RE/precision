use std::{error::Error, ops::ControlFlow};

use super::visitation_protocol::{visitation_protocol, visitation_protocol_with_context};
use super::{
    Projection, ProjectionVisitError, WireCharacters, WireNode, WireObject, WireSequence, WireText,
};

/// Visits sequence elements while retaining the first consumer or nested projection refusal.
///
/// Borrowed elements cannot escape the callback.
///
/// ```compile_fail,E0521
/// use precision_wire_model::{WireSequence, try_visit_elements};
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn escape(sequence: &dyn WireSequence) {
///     let mut retained = None;
///     let _ = try_visit_elements(sequence, &mut |node| {
///         retained = Some(node);
///         Ok::<_, Infallible>(ControlFlow::Continue(()))
///     });
/// }
/// ```
///
/// # Errors
/// Original consumer error or producer protocol refusal.
pub fn try_visit_elements<E: Error + 'static>(
    sequence: &dyn WireSequence,
    consumer: &mut impl FnMut(WireNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    visit_elements_with_context(None, sequence, consumer)
}

/// Visits sequence elements under the original source account.
///
/// # Errors
/// Original admission, consumer or producer protocol refusal.
pub fn try_visit_elements_in<E: Error + 'static>(
    context: &crate::SourceContext<'_>,
    sequence: &dyn WireSequence,
    consumer: &mut impl FnMut(WireNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    visit_elements_with_context(Some(context), sequence, consumer)
}

fn visit_elements_with_context<E: Error + 'static>(
    context: Option<&crate::SourceContext<'_>>,
    sequence: &dyn WireSequence,
    consumer: &mut impl FnMut(WireNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    visitation_protocol_with_context(context, |deliver| {
        sequence.visit_elements(&mut |node| deliver(&mut || consumer(node)))
    })
}

/// Visits object members while retaining the first consumer or nested projection refusal.
///
/// Borrowed names and members cannot escape the callback.
///
/// ```compile_fail,E0521
/// use precision_wire_model::{WireObject, try_visit_members};
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn escape(object: &dyn WireObject) {
///     let mut retained = None;
///     let _ = try_visit_members(object, &mut |name, _| {
///         retained = Some(name);
///         Ok::<_, Infallible>(ControlFlow::Continue(()))
///     });
/// }
/// ```
///
/// The member value is scoped independently of its name.
///
/// ```compile_fail,E0521
/// use precision_wire_model::{WireObject, try_visit_members};
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn escape(object: &dyn WireObject) {
///     let mut retained = None;
///     let _ = try_visit_members(object, &mut |_, value| {
///         retained = Some(value);
///         Ok::<_, Infallible>(ControlFlow::Continue(()))
///     });
/// }
/// ```
///
/// # Errors
/// Original consumer error or producer protocol refusal.
pub fn try_visit_members<E: Error + 'static>(
    object: &dyn WireObject,
    consumer: &mut impl FnMut(WireText<'_>, WireNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    visit_members_with_context(None, object, consumer)
}

/// Visits object members under the original source account.
///
/// # Errors
/// Original admission, consumer or producer protocol refusal.
pub fn try_visit_members_in<E: Error + 'static>(
    context: &crate::SourceContext<'_>,
    object: &dyn WireObject,
    consumer: &mut impl FnMut(WireText<'_>, WireNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    visit_members_with_context(Some(context), object, consumer)
}

fn visit_members_with_context<E: Error + 'static>(
    context: Option<&crate::SourceContext<'_>>,
    object: &dyn WireObject,
    consumer: &mut impl FnMut(WireText<'_>, WireNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    visitation_protocol_with_context(context, |deliver| {
        object.visit_members(&mut |name, node| deliver(&mut || consumer(name, node)))
    })
}

/// Visits represented names and their scoped value providers.
///
/// A represented member cannot lend its provider beyond the callback.
///
/// ```compile_fail,E0521
/// use precision_wire_model::{WireObject, try_visit_represented_members};
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn escape(object: &dyn WireObject) {
///     let mut retained = None;
///     let _ = try_visit_represented_members(object, &mut |_, value| {
///         retained = Some(value);
///         Ok::<_, Infallible>(ControlFlow::Continue(()))
///     });
/// }
/// ```
///
/// # Errors
/// Original consumer error or producer protocol refusal.
pub fn try_visit_represented_members<E: Error + 'static>(
    object: &dyn WireObject,
    consumer: &mut impl FnMut(WireText<'_>, &dyn super::WireValue) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    visit_represented_members_with_context(None, object, consumer)
}

/// Visits represented members under the original source account.
///
/// # Errors
/// Original admission, consumer or producer protocol refusal.
pub fn try_visit_represented_members_in<E: Error + 'static>(
    context: &crate::SourceContext<'_>,
    object: &dyn WireObject,
    consumer: &mut impl FnMut(WireText<'_>, &dyn super::WireValue) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    visit_represented_members_with_context(Some(context), object, consumer)
}

fn visit_represented_members_with_context<E: Error + 'static>(
    context: Option<&crate::SourceContext<'_>>,
    object: &dyn WireObject,
    consumer: &mut impl FnMut(WireText<'_>, &dyn super::WireValue) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    if let Some(context) = context {
        match context
            .local_source_checkpoint()
            .map_err(|source| ProjectionVisitError::Projection { source })?
        {
            Some(ControlFlow::Continue(())) => {
                return super::visitation_protocol::visit_local_represented_members(
                    context, object, consumer,
                );
            }
            Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            None => {}
        }
    }
    visitation_protocol_with_context(context, |deliver| {
        object.visit_represented_members(&mut |name, value| deliver(&mut || consumer(name, value)))
    })
}

/// Visits characters while retaining the first consumer or nested projection refusal.
///
/// # Errors
/// Original consumer error or producer protocol refusal.
pub fn try_visit_characters<E: Error + 'static>(
    characters: &dyn WireCharacters,
    consumer: &mut impl FnMut(char) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    visitation_protocol(|deliver| {
        characters.visit_characters(&mut |character| deliver(&mut || consumer(character)))
    })
}

/// Visits a text source while preserving the first consumer or projection refusal.
///
/// # Errors
/// Original consumer error or producer protocol refusal.
pub fn try_visit_text<E: Error + 'static>(
    text: WireText<'_>,
    consumer: &mut impl FnMut(char) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    try_visit_text_with_context(None, text, consumer)
}

/// Visits text with traversal state admitted by the original source account.
///
/// # Errors
/// Original source admission, consumer or producer protocol refusal.
pub fn try_visit_text_in<E: Error + 'static>(
    context: &crate::SourceContext<'_>,
    text: WireText<'_>,
    consumer: &mut impl FnMut(char) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    try_visit_text_with_context(Some(context), text, consumer)
}

pub(crate) fn try_visit_text_with_context<E: Error + 'static>(
    context: Option<&crate::SourceContext<'_>>,
    text: WireText<'_>,
    consumer: &mut impl FnMut(char) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, ProjectionVisitError<E>> {
    if let Some(context) = context {
        return super::visitation_protocol::visit_charged_text(context, text, consumer);
    }
    visitation_protocol(|deliver| {
        text.visit_characters(&mut |character| deliver(&mut || consumer(character)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;
    use std::convert::Infallible;

    #[test]
    fn represented_name_traversal_does_not_project_an_unselected_value() {
        #[derive(Debug)]
        struct Value<'a>(&'a std::cell::Cell<usize>);
        impl super::super::WireValue for Value<'_> {
            fn visit_root(&self, visitor: &mut super::super::NodeVisitor<'_>) -> ControlFlow<()> {
                self.0.set(self.0.get() + 1);
                visitor(WireNode::Boolean(true))
            }
        }
        #[derive(Debug)]
        struct Object<'a>(Value<'a>);
        impl WireObject for Object<'_> {
            fn visit_members(&self, _: &mut super::super::MemberVisitor<'_>) -> ControlFlow<()> {
                panic!("eager traversal entered")
            }
            fn visit_represented_members(
                &self,
                visitor: &mut super::super::RepresentedMemberVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireText::Utf8("name"), &self.0)
            }
        }
        let projections = std::cell::Cell::new(0);
        let object = Object(Value(&projections));
        let outcome = try_visit_represented_members(&object, &mut |_, _| {
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        })
        .unwrap();
        assert_eq!(outcome, Projection::Completed);
        assert_eq!(projections.get(), 0);
    }

    #[test]
    fn admitted_text_visit_refuses_before_the_consumer() {
        let account = LimitedScratchAccount::new(1);
        let context = crate::SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let mut visited = false;
        let outcome = try_visit_text_in(&context, WireText::Utf8("a"), &mut |_| {
            visited = true;
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        });
        assert!(matches!(
            outcome,
            Err(ProjectionVisitError::Projection {
                source: super::super::ProjectionError::Scratch(_)
            })
        ));
        assert!(!visited);
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn admitted_member_and_element_visits_preserve_siblings() {
        #[derive(Debug)]
        struct Container;
        impl WireObject for Container {
            fn visit_members(
                &self,
                visitor: &mut super::super::MemberVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireText::Utf8("field"), WireNode::Null)
            }
        }
        impl WireSequence for Container {
            fn visit_elements(
                &self,
                visitor: &mut super::super::NodeVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireNode::Null)
            }
        }
        for limit in [1, u64::MAX] {
            for sequence in [false, true] {
                let account = LimitedScratchAccount::new(limit);
                let context = crate::SourceContext::charged(&account);
                let sibling = context.reserve(1, 1).unwrap();
                let mut visited = false;
                let outcome = if sequence {
                    try_visit_elements_in(&context, &Container, &mut |_| {
                        visited = true;
                        Ok::<_, Infallible>(ControlFlow::Continue(()))
                    })
                } else {
                    try_visit_members_in(&context, &Container, &mut |_, _| {
                        visited = true;
                        Ok::<_, Infallible>(ControlFlow::Continue(()))
                    })
                };
                if limit == 1 {
                    assert!(matches!(
                        outcome,
                        Err(ProjectionVisitError::Projection {
                            source: super::super::ProjectionError::Scratch(_)
                        })
                    ));
                    assert!(!visited);
                } else {
                    assert!(matches!(outcome, Ok(Projection::Completed)));
                    assert!(visited);
                }
                assert_eq!(account.retained(), 1);
                drop(sibling);
                assert_eq!(account.retained(), 0);
            }
        }
    }
}
