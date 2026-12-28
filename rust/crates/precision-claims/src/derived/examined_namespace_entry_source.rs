//! Untagged examined-namespace source: the inline form is tried first, the reference form second (first success).

use precision_journal_model::AnalysisRevision;
use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, ModelProjectionError,
    ModelVisitor, Projection, SourceConstruction, SourceContext, SourceFieldVisitError,
    SourceModel, SourceNode, WireValue, construct_model_value, visit_source_field_occurrences,
};
use std::ops::ControlFlow;
use thiserror::Error;

use super::evidence::ExaminedNamespaceReference;
use super::examined_namespace::ExaminedNamespace;
use super::examined_namespace_entry::ExaminedNamespaceEntry;
use crate::NamespaceId;

const NAMESPACE: &str = "namespace";
const READ_REVISION: &str = "read_revision";
const NAMESPACE_POSITION: usize = 0;
const INLINE_REVISION_POSITION: usize = 1;
const REFERENCED_REVISION_POSITION: usize = 3;

/// Validation or scoped replay failure of an examined namespace entry.
#[derive(Debug, Error)]
pub enum ExaminedNamespaceEntrySourceError {
    /// Neither the inline form nor the reference form accepts the source.
    #[error("examined namespace matches neither the inline form nor the reference form")]
    Neither {
        /// Refusal of the inline form.
        inline: <ExaminedNamespace as SourceModel>::Error,
        /// Refusal of the reference form.
        reference: <ExaminedNamespaceReference as SourceModel>::Error,
    },
    /// The selected inline form failed during replay.
    #[error("examined inline namespace replay failed")]
    InlineReplay(#[source] <ExaminedNamespace as SourceModel>::Error),
    /// The selected referenced form failed during replay.
    #[error("examined namespace reference replay failed")]
    ReferenceReplay(#[source] <ExaminedNamespaceReference as SourceModel>::Error),
    /// The validated namespace identity failed during scope replay.
    #[error("examined namespace identity replay failed")]
    Namespace(
        #[source] SourceFieldVisitError<ModelProjectionError<<NamespaceId as SourceModel>::Error>>,
    ),
    /// The validated read revision failed during scope replay.
    #[error("examined namespace read revision replay failed")]
    ReadRevision(
        #[source]
        SourceFieldVisitError<ModelProjectionError<<AnalysisRevision as SourceModel>::Error>>,
    ),
    /// A required validated scope field disappeared during replay.
    #[error("examined namespace scope member {member} is absent during replay")]
    MissingScope {
        /// Original declared field name.
        member: &'static str,
    },
}

enum Form {
    Inline,
    Referenced,
}

/// Select before constructing. A losing alternative must not retain a partial payload.
fn select_form(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), Form>, ExaminedNamespaceEntrySourceError> {
    match ExaminedNamespace::with_source(
        &precision_wire_model::ModelOperation::raw(context),
        source,
        &mut |_| ControlFlow::Continue(()),
    ) {
        Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
        Ok(Projection::Completed) => Ok(ControlFlow::Continue(Form::Inline)),
        Err(inline) => {
            if context
                .checkpoint()
                .map_err(|source| {
                    ExaminedNamespaceEntrySourceError::InlineReplay(
                        precision_wire_model::ObjectModelError::Projection(source),
                    )
                })?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let outcome = ExaminedNamespaceReference::with_source(
                &precision_wire_model::ModelOperation::raw(context),
                source,
                &mut |_| ControlFlow::Continue(()),
            )
            // Keep both concrete errors in the result. Their nested diagnostic owners move with them.
            .map_err(|reference| ExaminedNamespaceEntrySourceError::Neither {
                inline,
                reference,
            })?;
            Ok(match outcome {
                Projection::Stopped => ControlFlow::Break(()),
                Projection::Completed => ControlFlow::Continue(Form::Referenced),
            })
        }
    }
}

fn with_selected_entry(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    visitor: &mut dyn FnMut(usize, &dyn WireValue) -> ControlFlow<()>,
) -> Result<Projection, ExaminedNamespaceEntrySourceError> {
    let ControlFlow::Continue(form) = select_form(context, source)? else {
        return Ok(Projection::Stopped);
    };
    match form {
        Form::Inline => ExaminedNamespace::with_source(
            &precision_wire_model::ModelOperation::raw(context),
            source,
            &mut |value| visitor(INLINE_REVISION_POSITION, value),
        )
        .map_err(ExaminedNamespaceEntrySourceError::InlineReplay),
        Form::Referenced => ExaminedNamespaceReference::with_source(
            &precision_wire_model::ModelOperation::raw(context),
            source,
            &mut |value| visitor(REFERENCED_REVISION_POSITION, value),
        )
        .map_err(ExaminedNamespaceEntrySourceError::ReferenceReplay),
    }
}

/// Validates the complete entry and reads its fixed owner and execution view.
pub(super) fn read_entry_scope(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), (NamespaceId, AnalysisRevision)>, ExaminedNamespaceEntrySourceError> {
    let mut namespace = None;
    let mut revision = None;
    let mut failure = None;
    let outcome = with_selected_entry(context, source, &mut |revision_position, _| {
        let scope = (|| {
            let found = visit_source_field_occurrences(
                source,
                NAMESPACE,
                NAMESPACE_POSITION,
                &mut |_, occurrence, _| {
                    let ControlFlow::Continue(value) =
                        construct_model_value::<NamespaceId, _>(context, &occurrence)?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    namespace = Some(value);
                    Ok(ControlFlow::Continue(()))
                },
            )
            .map_err(ExaminedNamespaceEntrySourceError::Namespace)?;
            if found == Projection::Stopped {
                return Ok(ControlFlow::Break(()));
            }
            let found = visit_source_field_occurrences(
                source,
                READ_REVISION,
                revision_position,
                &mut |_, occurrence, _| {
                    let ControlFlow::Continue(value) =
                        construct_model_value::<AnalysisRevision, _>(context, &occurrence)?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    revision = Some(value);
                    Ok(ControlFlow::Continue(()))
                },
            )
            .map_err(ExaminedNamespaceEntrySourceError::ReadRevision)?;
            Ok::<_, ExaminedNamespaceEntrySourceError>(found.into())
        })();
        match scope {
            Ok(flow) => flow,
            Err(error) => {
                failure = Some(error);
                ControlFlow::Break(())
            }
        }
    })?;
    if let Some(error) = failure {
        return Err(error);
    }
    if outcome == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue((
        namespace.ok_or(ExaminedNamespaceEntrySourceError::MissingScope { member: NAMESPACE })?,
        revision.ok_or(ExaminedNamespaceEntrySourceError::MissingScope {
            member: READ_REVISION,
        })?,
    )))
}

/// Constructs the entry from its inline form, or from its reference form when the inline form refuses it.
impl SourceConstruction for ExaminedNamespaceEntry {
    type Value = Self;

    fn construct_direct(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, ExaminedNamespaceEntrySourceError> {
        let ControlFlow::Continue(form) = select_form(model_operation.context(), source)? else {
            return Ok(ControlFlow::Break(()));
        };
        match form {
            Form::Inline => model_operation
                .with_child(ExaminedNamespaceEntrySourceError::InlineReplay, |child| {
                    ExaminedNamespace::construct_direct(child, source)
                })
                .map(|flow| flow.map_continue(Self::Inline)),
            Form::Referenced => model_operation
                .with_child(
                    ExaminedNamespaceEntrySourceError::ReferenceReplay,
                    |child| ExaminedNamespaceReference::construct_direct(child, source),
                )
                .map(|flow| flow.map_continue(Self::Referenced)),
        }
    }
}

impl SourceModel for ExaminedNamespaceEntry {
    type Error = ExaminedNamespaceEntrySourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;

        match source {
            ExaminedNamespaceEntrySourceError::Neither { inline, reference } => {
                ExaminedNamespace::classify_source_failure(inline).alternatives(
                    ExaminedNamespaceReference::classify_source_failure(reference),
                )
            }
            ExaminedNamespaceEntrySourceError::InlineReplay(_)
            | ExaminedNamespaceEntrySourceError::ReferenceReplay(_)
            | ExaminedNamespaceEntrySourceError::Namespace(_)
            | ExaminedNamespaceEntrySourceError::ReadRevision(_)
            | ExaminedNamespaceEntrySourceError::MissingScope { .. } => SourceFailureClass::Unknown,
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            ExaminedNamespaceEntrySourceError::Neither { inline, reference } => {
                if ExaminedNamespace::visit_source_failure_diagnostics(inline, visitor)?.is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                ExaminedNamespaceReference::visit_source_failure_diagnostics(reference, visitor)
            }
            ExaminedNamespaceEntrySourceError::InlineReplay(source) => {
                ExaminedNamespace::visit_source_failure_diagnostics(source, visitor)
            }
            ExaminedNamespaceEntrySourceError::ReferenceReplay(source) => {
                ExaminedNamespaceReference::visit_source_failure_diagnostics(source, visitor)
            }
            ExaminedNamespaceEntrySourceError::Namespace(source) => source.visit_diagnostics(
                |source, visitor| {
                    source.visit_diagnostics(NamespaceId::visit_source_failure_diagnostics, visitor)
                },
                visitor,
            ),
            ExaminedNamespaceEntrySourceError::ReadRevision(source) => source.visit_diagnostics(
                |source, visitor| {
                    source.visit_diagnostics(
                        AnalysisRevision::visit_source_failure_diagnostics,
                        visitor,
                    )
                },
                visitor,
            ),
            ExaminedNamespaceEntrySourceError::MissingScope { .. } => Ok(ControlFlow::Continue(())),
        }
    }

    fn with_source(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let context = model_operation.context();
        with_selected_entry(context, source, &mut |_, value| visitor(value))
    }
}

impl BufferedSourceConstruction for ExaminedNamespaceEntry {
    type Value = Self;

    fn construct_buffered(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, ExaminedNamespaceEntrySourceError> {
        <Self as SourceConstruction>::construct_direct(model_operation, source.node())
    }
}

impl BufferedSourceModel for ExaminedNamespaceEntry {
    type Error = ExaminedNamespaceEntrySourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <Self as SourceModel>::classify_source_failure(source)
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Self as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_buffered_source(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <Self as SourceModel>::with_source(model_operation, source.node(), visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_wire_model::{
        ObjectModelError, ProjectionError, SourceFailureClass, SourceShape, SourceShapeError,
    };

    #[test]
    fn both_namespace_alternatives_must_reject_semantically() {
        let shape = || SourceShapeError::Mismatch {
            expected: SourceShape::Object,
            found: SourceShape::Null,
        };
        let both = ExaminedNamespaceEntrySourceError::Neither {
            inline: ObjectModelError::Shape(shape()),
            reference: ObjectModelError::Shape(shape()),
        };
        let later_fault = ExaminedNamespaceEntrySourceError::Neither {
            inline: ObjectModelError::Shape(shape()),
            reference: ObjectModelError::Projection(ProjectionError::ZeroRoot),
        };
        let earlier_fault = ExaminedNamespaceEntrySourceError::Neither {
            inline: ObjectModelError::Projection(ProjectionError::ZeroRoot),
            reference: ObjectModelError::Shape(shape()),
        };
        assert_eq!(
            ExaminedNamespaceEntry::classify_source_failure(&both),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            ExaminedNamespaceEntry::classify_source_failure(&later_fault),
            SourceFailureClass::Operational
        );
        assert_eq!(
            ExaminedNamespaceEntry::classify_source_failure(&earlier_fault),
            SourceFailureClass::Operational
        );
    }

    #[test]
    fn diagnostic_traversal_preserves_both_alternative_errors() {
        let shape = || SourceShapeError::Mismatch {
            expected: SourceShape::Object,
            found: SourceShape::Null,
        };
        let mut source = ExaminedNamespaceEntrySourceError::Neither {
            inline: ObjectModelError::Shape(shape()),
            reference: ObjectModelError::Projection(ProjectionError::ZeroRoot),
        };
        let mut visitor = |_| panic!("these errors own no diagnostic custody");
        assert!(
            ExaminedNamespaceEntry::visit_source_failure_diagnostics(&mut source, &mut visitor)
                .unwrap()
                .is_continue()
        );
        assert!(
            matches!(source, ExaminedNamespaceEntrySourceError::Neither { inline, reference }
            if matches!(inline, ObjectModelError::Shape(_))
                && matches!(reference, ObjectModelError::Projection(ProjectionError::ZeroRoot)))
        );
    }
}
