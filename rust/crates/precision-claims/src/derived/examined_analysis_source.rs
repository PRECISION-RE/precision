//! Bounded examined-analysis validation with strict namespace order and coherent incarnation.

use std::cell::RefCell;
use std::fmt;
use std::ops::ControlFlow;

use precision_journal_model::AnalysisRevision;
use precision_wire_model::{
    CollectionSourceError, ConstructionContext, MemberVisitor, ModelOperation, ModelVisitor,
    NodeVisitor, Projection, SourceConstruction, SourceModel, SourceNode, SourceObject,
    SourceSequence, SourceShape, SourceShapeError, WireNode, WireObject, WireSequence, WireText,
    WireValue, visit_child_in, visit_source_member_occurrences_in, visit_source_sequence_in,
};
use thiserror::Error;

use super::examined_namespace_checks::ExaminedNamespaceChecks;
use super::examined_namespace_entry::ExaminedNamespaceEntry;
use super::examined_namespace_entry_source::{ExaminedNamespaceEntrySourceError, read_entry_scope};
use crate::ExaminedAnalysisError;

const REVISION: &str = "revision";
const NAMESPACES: &str = "namespaces";
const TRANSFER_CARRIER_COUNT: usize = 2;

/// Revision lookup and member visitation state.
const REVISION_STATE_BYTES: u64 = (std::mem::size_of::<Option<AnalysisRevision>>()
    + std::mem::size_of::<bool>()
    + std::mem::size_of::<Result<Projection, CollectionSourceError<ExaminedAnalysisMemberError>>>()
    + std::mem::size_of::<Result<ControlFlow<(), AnalysisRevision>, ExaminedAnalysisSourceError>>()
    + std::mem::size_of::<
        Result<precision_wire_model::ScratchGrant<'_>, precision_wire_model::ScratchRefusal>,
    >()
    + std::mem::size_of::<precision_wire_model::ScratchGrant<'_>>())
    as u64;

/// Revision transfer and validation return carriers.
const VALIDATION_RESULT_BYTES: u64 = (std::mem::size_of::<AnalysisRevision>()
    + std::mem::size_of::<Result<ControlFlow<(), AnalysisRevision>, ExaminedAnalysisSourceError>>()
    + std::mem::size_of::<
        Result<
            ControlFlow<(), AnalysisRevision>,
            precision_wire_model::TypedFailureBoundaryError<ExaminedAnalysisSourceError>,
        >,
    >()
    + std::mem::size_of::<precision_wire_model::TypedFailureCapture>()
    + {
        let revision = TRANSFER_CARRIER_COUNT
            * std::mem::size_of::<(
                &precision_wire_model::SourceContext<'_>,
                &SourceObject<'_>,
                precision_wire_model::ScratchGrant<'_>,
            )>()
            + std::mem::size_of::<
                fn(
                    &precision_wire_model::TypedFailureCapture,
                    (
                        &precision_wire_model::SourceContext<'_>,
                        &SourceObject<'_>,
                        precision_wire_model::ScratchGrant<'_>,
                    ),
                )
                    -> Result<ControlFlow<(), AnalysisRevision>, ExaminedAnalysisSourceError>,
            >();
        let namespaces = TRANSFER_CARRIER_COUNT
            * std::mem::size_of::<(
                &precision_wire_model::SourceContext<'_>,
                &SourceObject<'_>,
                AnalysisRevision,
                Option<&mut NamespaceTarget<'_, '_, '_>>,
                precision_wire_model::ScratchGrant<'_>,
            )>()
            + std::mem::size_of::<
                fn(
                    &precision_wire_model::TypedFailureCapture,
                    (
                        &precision_wire_model::SourceContext<'_>,
                        &SourceObject<'_>,
                        AnalysisRevision,
                        Option<&mut NamespaceTarget<'_, '_, '_>>,
                        precision_wire_model::ScratchGrant<'_>,
                    ),
                )
                    -> Result<ControlFlow<(), AnalysisRevision>, ExaminedAnalysisSourceError>,
            >();
        if revision > namespaces {
            revision
        } else {
            namespaces
        }
    }
    + std::mem::size_of::<
        Result<precision_wire_model::ScratchGrant<'_>, precision_wire_model::ScratchRefusal>,
    >()
    + std::mem::size_of::<precision_wire_model::ScratchGrant<'_>>())
    as u64;

/// Namespace validation state and its return carrier.
const NAMESPACE_STATE_BYTES: u64 = (std::mem::size_of::<Option<ExaminedNamespaceChecks>>()
    + std::mem::size_of::<ExaminedNamespaceChecks>()
    + std::mem::size_of::<Option<ExaminedAnalysisSourceError>>()
    + std::mem::size_of::<Result<Projection, CollectionSourceError<ExaminedAnalysisMemberError>>>()
    + std::mem::size_of::<
        Result<precision_wire_model::ScratchGrant<'_>, precision_wire_model::ScratchRefusal>,
    >()
    + std::mem::size_of::<precision_wire_model::ScratchGrant<'_>>())
    as u64;

/// Invalid examined-analysis member name, repetition, revision or namespaces.
#[derive(Debug, Error)]
pub enum ExaminedAnalysisMemberError {
    /// Original member-name projection protocol failure.
    #[error("examined analysis member name projection failed")]
    Projection(#[source] precision_wire_model::ProjectionError),
    /// A member outside the declared pair of members.
    #[error("unknown examined analysis member of {decoded_bytes} bytes")]
    Unknown {
        /// Decoded byte length of the refused name.
        decoded_bytes: usize,
    },
    /// A declared member appears more than once.
    #[error("examined analysis member {member} repeats")]
    Duplicate {
        /// Declared member name.
        member: &'static str,
    },
    /// The namespaces are not a sequence.
    #[error("examined analysis namespaces are not a sequence")]
    NamespacesShape(#[source] SourceShapeError),
    /// The revision is not a valid analysis revision.
    #[error("examined analysis revision is invalid")]
    Revision(#[source] <AnalysisRevision as SourceModel>::Error),
    /// The namespace sequence is invalid or its protocol failed.
    #[error("examined analysis namespaces are invalid")]
    Namespaces(#[source] CollectionSourceError<ExaminedNamespaceEntrySourceError>),
}

/// Source failure of an examined analysis.
#[derive(Debug, Error)]
pub enum ExaminedAnalysisSourceError {
    /// The source is not an object.
    #[error("invalid examined analysis source representation")]
    Shape(#[from] SourceShapeError),
    /// The members are not the declared pair of valid members.
    #[error("invalid examined analysis members")]
    Members(#[from] CollectionSourceError<ExaminedAnalysisMemberError>),
    /// The namespace sequence failed while it was projected; validation admitted it, so this is a protocol fault.
    #[error("examined analysis namespaces failed while projected")]
    Namespaces(#[source] CollectionSourceError<ExaminedNamespaceEntrySourceError>),
    /// A declared member is absent.
    #[error("examined analysis member {member} is absent")]
    Missing {
        /// Declared member name.
        member: &'static str,
    },
    /// The analysis violates the examined-owner rules, reported as the owned validation reports them.
    #[error("examined analysis violates its owner rules")]
    Validation(#[from] ExaminedAnalysisError),
    /// The pass refused the scratch that retaining the namespace entries needs.
    #[error("examined analysis source scratch refused")]
    Scratch(#[from] ::precision_wire_model::ScratchRefusal),
    /// A namespace sequence could not obtain the admitted capacity.
    #[error("examined namespace allocation failed")]
    Allocation(#[source] std::collections::TryReserveError),
    /// The original backing could not be retained with the completed analysis.
    #[error("examined namespace capacity transfer failed")]
    ConstructionCapacity(#[from] precision_wire_model::ConstructionCapacityError),
    /// A claimed typed stop did not return its original cause.
    #[error("examined analysis typed stop has no returned cause")]
    UnreportedTypedFailure,
}

impl From<precision_wire_model::ProjectionError> for ExaminedAnalysisSourceError {
    fn from(source: precision_wire_model::ProjectionError) -> Self {
        Self::Members(CollectionSourceError::Producer(source))
    }
}

fn projection_stopped() -> Result<bool, ExaminedAnalysisSourceError> {
    Ok(precision_wire_model::projection_checkpoint()?.is_break())
}

fn record_replay_failure(
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &RefCell<Option<ExaminedAnalysisSourceError>>,
    error: ExaminedAnalysisSourceError,
) {
    capture.retain_failure(
        failure,
        || error,
        |source| ExaminedAnalysisSourceError::Members(CollectionSourceError::Producer(source)),
    );
}

fn read_revision(
    context: &::precision_wire_model::SourceContext<'_>,
    object: &SourceObject<'_>,
) -> Result<ControlFlow<(), AnalysisRevision>, ExaminedAnalysisSourceError> {
    if projection_stopped()? {
        return Ok(ControlFlow::Break(()));
    }
    let revision_memory = context.reserve(1, REVISION_STATE_BYTES);
    if projection_stopped()? {
        return Ok(ControlFlow::Break(()));
    }
    let revision_memory = revision_memory?;
    precision_wire_model::with_typed_failure_state(
        (context, object, revision_memory),
        guarded_revision,
    )
    .map_err(|error| match error {
        precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
        precision_wire_model::TypedFailureBoundaryError::Unreported => {
            ExaminedAnalysisSourceError::UnreportedTypedFailure
        }
    })
}

fn guarded_revision(
    capture: &precision_wire_model::TypedFailureCapture,
    (context, object, revision_memory): (
        &precision_wire_model::SourceContext<'_>,
        &SourceObject<'_>,
        precision_wire_model::ScratchGrant<'_>,
    ),
) -> Result<ControlFlow<(), AnalysisRevision>, ExaminedAnalysisSourceError> {
    let outcome = match read_revision_values(context, object) {
        Err(source) => match capture.capture() {
            Ok(true) => Err(source),
            Ok(false) => Ok(ControlFlow::Break(())),
            Err(protocol) => Err(ExaminedAnalysisSourceError::Members(
                CollectionSourceError::Producer(protocol),
            )),
        },
        Ok(outcome) => Ok(outcome),
    };
    drop(revision_memory);
    if outcome.is_ok() && projection_stopped()? {
        return Ok(ControlFlow::Break(()));
    }
    outcome
}

fn read_revision_values(
    context: &precision_wire_model::SourceContext<'_>,
    object: &SourceObject<'_>,
) -> Result<ControlFlow<(), AnalysisRevision>, ExaminedAnalysisSourceError> {
    let mut revision: Option<AnalysisRevision> = None;
    let mut namespaces_seen = false;
    let outcome =
        visit_source_member_occurrences_in(context, object, &mut |name, _occurrence, node| {
            let ControlFlow::Continue(is_revision) = name
                .try_equals_in(REVISION, context)
                .map_err(ExaminedAnalysisMemberError::Projection)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if is_revision {
                if revision.is_some() {
                    return Err(ExaminedAnalysisMemberError::Duplicate { member: REVISION });
                }
                let ControlFlow::Continue(value) =
                    <AnalysisRevision as SourceConstruction>::construct_direct(
                        &precision_wire_model::ModelOperation::raw(context),
                        node,
                    )
                    .map_err(ExaminedAnalysisMemberError::Revision)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                revision = Some(value);
            } else if match name
                .try_equals_in(NAMESPACES, context)
                .map_err(ExaminedAnalysisMemberError::Projection)?
            {
                ControlFlow::Continue(matched) => matched,
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
            } {
                if namespaces_seen {
                    return Err(ExaminedAnalysisMemberError::Duplicate { member: NAMESPACES });
                }
                namespaces_seen = true;
            } else {
                return Err(ExaminedAnalysisMemberError::Unknown {
                    decoded_bytes: name.utf8_len(),
                });
            }
            Ok(ControlFlow::Continue(()))
        })
        .map_err(ExaminedAnalysisSourceError::Members)?;
    if outcome == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    let revision = revision.ok_or(ExaminedAnalysisSourceError::Missing { member: REVISION })?;
    if !namespaces_seen {
        return Err(ExaminedAnalysisSourceError::Missing { member: NAMESPACES });
    }
    Ok(ControlFlow::Continue(revision))
}

/// Reads the revision before replaying namespace validation under its incarnation.
fn validate(
    context: &::precision_wire_model::SourceContext<'_>,
    object: &SourceObject<'_>,
    retain: Option<&mut NamespaceTarget<'_, '_, '_>>,
) -> Result<ControlFlow<(), AnalysisRevision>, ExaminedAnalysisSourceError> {
    if projection_stopped()? {
        return Ok(ControlFlow::Break(()));
    }
    let result_memory = context.reserve(1, VALIDATION_RESULT_BYTES);
    if projection_stopped()? {
        return Ok(ControlFlow::Break(()));
    }
    let _result_memory = result_memory?;
    let ControlFlow::Continue(revision) = read_revision(context, object)? else {
        return Ok(ControlFlow::Break(()));
    };
    if projection_stopped()? {
        return Ok(ControlFlow::Break(()));
    }
    let namespace_memory = context.reserve(1, NAMESPACE_STATE_BYTES);
    if projection_stopped()? {
        return Ok(ControlFlow::Break(()));
    }
    let namespace_memory = namespace_memory?;
    precision_wire_model::with_typed_failure_state(
        (context, object, revision, retain, namespace_memory),
        guarded_namespaces,
    )
    .map_err(|error| match error {
        precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
        precision_wire_model::TypedFailureBoundaryError::Unreported => {
            ExaminedAnalysisSourceError::UnreportedTypedFailure
        }
    })
}

/// Owned entries and their original capacity. Drop the values before their grant on failure.
struct NamespaceTarget<'context, 'account, 'capacity> {
    values: Vec<ExaminedNamespaceEntry>,
    charged: Option<precision_wire_model::ScratchGrant<'account>>,
    scope: ConstructionContext<'context, 'account, 'capacity>,
}

fn guarded_namespaces(
    capture: &precision_wire_model::TypedFailureCapture,
    (context, object, revision, retain, namespace_memory): (
        &precision_wire_model::SourceContext<'_>,
        &SourceObject<'_>,
        AnalysisRevision,
        Option<&mut NamespaceTarget<'_, '_, '_>>,
        precision_wire_model::ScratchGrant<'_>,
    ),
) -> Result<ControlFlow<(), AnalysisRevision>, ExaminedAnalysisSourceError> {
    let outcome = match validate_namespace_values(context, object, revision, retain) {
        Err(source) => match capture.capture() {
            Ok(true) => Err(source),
            Ok(false) => Ok(ControlFlow::Break(())),
            Err(protocol) => Err(ExaminedAnalysisSourceError::Members(
                CollectionSourceError::Producer(protocol),
            )),
        },
        Ok(outcome) => Ok(outcome),
    };
    drop(namespace_memory);
    if outcome.is_ok() && projection_stopped()? {
        return Ok(ControlFlow::Break(()));
    }
    outcome
}

fn validate_namespace_values(
    context: &precision_wire_model::SourceContext<'_>,
    object: &SourceObject<'_>,
    revision: AnalysisRevision,
    mut retain: Option<&mut NamespaceTarget<'_, '_, '_>>,
) -> Result<ControlFlow<(), AnalysisRevision>, ExaminedAnalysisSourceError> {
    let mut checks: Option<ExaminedNamespaceChecks> = None;
    let mut refused = None;
    let outcome =
        visit_source_member_occurrences_in(context, object, &mut |name, _occurrence, node| {
            let ControlFlow::Continue(matches) = name
                .try_equals_in(NAMESPACES, context)
                .map_err(ExaminedAnalysisMemberError::Projection)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if matches {
                let SourceNode::Sequence(sequence) = node else {
                    return Err(ExaminedAnalysisMemberError::NamespacesShape(
                        SourceShapeError::Mismatch {
                            expected: SourceShape::Sequence,
                            found: node.shape(),
                        },
                    ));
                };
                let mut namespaces = ExaminedNamespaceChecks::new(revision.incarnation);
                let outcome = visit_source_sequence_in(context, sequence, &mut |element| {
                    if let Some(target) = &mut retain {
                        let ControlFlow::Continue(entry) =
                            ExaminedNamespaceEntry::construct_direct(
                                &ModelOperation::raw_construction(target.scope),
                                element,
                            )?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        namespaces.admit(entry.namespace(), entry.read_revision());
                        let operation = ModelOperation::raw_construction(target.scope);
                        return Ok(
                            match operation.push_sequence(
                                &mut target.values,
                                &mut target.charged,
                                entry,
                                ExaminedAnalysisSourceError::Allocation,
                            ) {
                                Ok(flow) => flow,
                                Err(source) => {
                                    refused = Some(source);
                                    ControlFlow::Break(())
                                }
                            },
                        );
                    }
                    let ControlFlow::Continue((namespace, read_revision)) =
                        read_entry_scope(context, element)?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    namespaces.admit(namespace, read_revision);
                    Ok::<_, ExaminedNamespaceEntrySourceError>(ControlFlow::Continue(()))
                })
                .map_err(ExaminedAnalysisMemberError::Namespaces)?;
                if outcome == Projection::Stopped {
                    return Ok(ControlFlow::Break(()));
                }
                checks = Some(namespaces);
            }
            Ok(ControlFlow::Continue(()))
        });
    finish_namespace_validation(outcome, refused, checks, revision)
}

fn finish_namespace_validation(
    outcome: Result<Projection, CollectionSourceError<ExaminedAnalysisMemberError>>,
    refused: Option<ExaminedAnalysisSourceError>,
    checks: Option<ExaminedNamespaceChecks>,
    revision: AnalysisRevision,
) -> Result<ControlFlow<(), AnalysisRevision>, ExaminedAnalysisSourceError> {
    let outcome = outcome.map_err(ExaminedAnalysisSourceError::Members)?;
    if let Some(refusal) = refused {
        return Err(refusal);
    }
    if outcome == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    let checks = checks.ok_or(ExaminedAnalysisSourceError::Missing { member: NAMESPACES })?;
    checks.finish()?;
    Ok(ControlFlow::Continue(revision))
}

/// Borrowed namespace sequence of the validated analysis, projected element by element.
struct NamespacesSource<'source, 'scope> {
    context: ::precision_wire_model::SourceContext<'source>,
    sequence: &'source SourceSequence<'source>,
    capture: &'scope precision_wire_model::TypedFailureCapture,
    failure: &'scope RefCell<Option<ExaminedAnalysisSourceError>>,
}

impl WireValue for NamespacesSource<'_, '_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl WireSequence for NamespacesSource<'_, '_> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        let projected = visit_source_sequence_in(&self.context, self.sequence, &mut |element| {
            let mut flow = ControlFlow::Continue(());
            let outcome = <ExaminedNamespaceEntry as SourceModel>::with_source(
                &precision_wire_model::ModelOperation::raw(&self.context),
                element,
                &mut |view: &dyn WireValue| {
                    flow = visit_child_in(&self.context, view, visitor);
                    flow
                },
            );
            match outcome {
                Ok(Projection::Completed) => Ok(flow),
                Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
                Err(source) => Err(source),
            }
        });
        match projected {
            Ok(Projection::Completed) => ControlFlow::Continue(()),
            Ok(Projection::Stopped) => ControlFlow::Break(()),
            Err(error) => {
                record_replay_failure(
                    self.capture,
                    self.failure,
                    ExaminedAnalysisSourceError::Namespaces(error),
                );
                ControlFlow::Break(())
            }
        }
    }
}

/// Validated revision and replayed namespace sequence.
struct ExaminedAnalysisSource<'source, 'scope> {
    context: ::precision_wire_model::SourceContext<'source>,
    object: &'source SourceObject<'source>,
    revision: AnalysisRevision,
    capture: &'scope precision_wire_model::TypedFailureCapture,
    failure: RefCell<Option<ExaminedAnalysisSourceError>>,
}

impl WireValue for ExaminedAnalysisSource<'_, '_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for ExaminedAnalysisSource<'_, '_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        visit_child_in(&self.context, &self.revision, &mut |node| {
            visitor(WireText::Utf8(REVISION), node)
        })?;
        let projected =
            visit_source_member_occurrences_in(&self.context, self.object, &mut |name,
                                                                                 _occurrence,
                                                                                 node|
             -> Result<
                ControlFlow<()>,
                ExaminedAnalysisMemberError,
            > {
                let ControlFlow::Continue(matches) = name
                    .try_equals_in(NAMESPACES, &self.context)
                    .map_err(ExaminedAnalysisMemberError::Projection)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                if !matches {
                    return Ok(ControlFlow::Continue(()));
                }
                let SourceNode::Sequence(sequence) = node else {
                    return Ok(ControlFlow::Break(()));
                };
                if precision_wire_model::projection_checkpoint()
                    .map_err(ExaminedAnalysisMemberError::Projection)?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                let namespaces_memory = self.context.reserve(
                    1,
                    (size_of::<NamespacesSource<'_, '_>>()
                        + size_of::<precision_wire_model::ScratchGrant<'_>>())
                        as u64,
                );
                if precision_wire_model::projection_checkpoint()
                    .map_err(ExaminedAnalysisMemberError::Projection)?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                let _namespaces = match namespaces_memory {
                    Ok(grant) => grant,
                    Err(source) => {
                        record_replay_failure(
                            self.capture,
                            &self.failure,
                            ExaminedAnalysisSourceError::Scratch(source),
                        );
                        return Ok(ControlFlow::Break(()));
                    }
                };
                let namespaces = NamespacesSource {
                    context: self.context,
                    sequence,
                    capture: self.capture,
                    failure: &self.failure,
                };
                let flow = visitor(WireText::Utf8(NAMESPACES), WireNode::Sequence(&namespaces));
                if self.failure.borrow().is_some() {
                    return Ok(ControlFlow::Break(()));
                }
                Ok(flow)
            });
        match projected {
            Ok(Projection::Completed) => ControlFlow::Continue(()),
            Ok(Projection::Stopped) => ControlFlow::Break(()),
            Err(error) => {
                record_replay_failure(
                    self.capture,
                    &self.failure,
                    ExaminedAnalysisSourceError::Members(error),
                );
                ControlFlow::Break(())
            }
        }
    }

    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        visitor(WireText::Utf8(REVISION), &self.revision)?;
        let projected =
            visit_source_member_occurrences_in(&self.context, self.object, &mut |name, _, node| {
                let ControlFlow::Continue(matches) = name
                    .try_equals_in(NAMESPACES, &self.context)
                    .map_err(ExaminedAnalysisMemberError::Projection)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                if !matches {
                    return Ok(ControlFlow::Continue(()));
                }
                let SourceNode::Sequence(sequence) = node else {
                    return Ok(ControlFlow::Break(()));
                };
                let project = |root: &mut NodeVisitor<'_>| {
                    precision_wire_model::project_represented_sequence(
                        &self.context,
                        self.capture,
                        &self.failure,
                        |source| {
                            ExaminedAnalysisSourceError::Members(CollectionSourceError::Producer(
                                source,
                            ))
                        },
                        ExaminedAnalysisSourceError::Scratch,
                        || NamespacesSource {
                            context: self.context,
                            sequence,
                            capture: self.capture,
                            failure: &self.failure,
                        },
                        root,
                    )
                };
                Ok::<_, ExaminedAnalysisMemberError>(precision_wire_model::visit_represented_value(
                    &self.context,
                    WireText::Utf8(NAMESPACES),
                    self.capture,
                    &self.failure,
                    |source| {
                        ExaminedAnalysisSourceError::Members(CollectionSourceError::Producer(
                            source,
                        ))
                    },
                    ExaminedAnalysisSourceError::Scratch,
                    project,
                    visitor,
                ))
            });
        match projected {
            Ok(Projection::Completed) => ControlFlow::Continue(()),
            Ok(Projection::Stopped) => ControlFlow::Break(()),
            Err(error) => {
                record_replay_failure(
                    self.capture,
                    &self.failure,
                    ExaminedAnalysisSourceError::Members(error),
                );
                ControlFlow::Break(())
            }
        }
    }
}

impl SourceModel for crate::ExaminedAnalysis {
    type Error = ExaminedAnalysisSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;

        match source {
            ExaminedAnalysisSourceError::Shape(_)
            | ExaminedAnalysisSourceError::Missing { .. }
            | ExaminedAnalysisSourceError::Validation(_) => SourceFailureClass::SemanticRejection,
            ExaminedAnalysisSourceError::Members(source) => {
                source.classify(|member| match member {
                    ExaminedAnalysisMemberError::Projection(_) => SourceFailureClass::Operational,
                    ExaminedAnalysisMemberError::Unknown { .. }
                    | ExaminedAnalysisMemberError::Duplicate { .. }
                    | ExaminedAnalysisMemberError::NamespacesShape(_) => {
                        SourceFailureClass::SemanticRejection
                    }
                    ExaminedAnalysisMemberError::Revision(source) => {
                        AnalysisRevision::classify_source_failure(source)
                    }
                    ExaminedAnalysisMemberError::Namespaces(source) => {
                        source.classify(ExaminedNamespaceEntry::classify_source_failure)
                    }
                })
            }
            ExaminedAnalysisSourceError::Namespaces(_) => SourceFailureClass::Unknown,
            ExaminedAnalysisSourceError::Scratch(_)
            | ExaminedAnalysisSourceError::Allocation(_)
            | ExaminedAnalysisSourceError::ConstructionCapacity(_)
            | ExaminedAnalysisSourceError::UnreportedTypedFailure => {
                SourceFailureClass::Operational
            }
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            ExaminedAnalysisSourceError::Members(source) => source.visit_diagnostics(
                |member, visitor| match member {
                    ExaminedAnalysisMemberError::Revision(source) => {
                        AnalysisRevision::visit_source_failure_diagnostics(source, visitor)
                    }
                    ExaminedAnalysisMemberError::Namespaces(source) => source.visit_diagnostics(
                        ExaminedNamespaceEntry::visit_source_failure_diagnostics,
                        visitor,
                    ),
                    ExaminedAnalysisMemberError::Projection(_)
                    | ExaminedAnalysisMemberError::Unknown { .. }
                    | ExaminedAnalysisMemberError::Duplicate { .. }
                    | ExaminedAnalysisMemberError::NamespacesShape(_) => {
                        Ok(ControlFlow::Continue(()))
                    }
                },
                visitor,
            ),
            ExaminedAnalysisSourceError::Namespaces(source) => source.visit_diagnostics(
                ExaminedNamespaceEntry::visit_source_failure_diagnostics,
                visitor,
            ),
            ExaminedAnalysisSourceError::Shape(_)
            | ExaminedAnalysisSourceError::Missing { .. }
            | ExaminedAnalysisSourceError::Validation(_)
            | ExaminedAnalysisSourceError::Scratch(_)
            | ExaminedAnalysisSourceError::Allocation(_)
            | ExaminedAnalysisSourceError::ConstructionCapacity(_)
            | ExaminedAnalysisSourceError::UnreportedTypedFailure => Ok(ControlFlow::Continue(())),
        }
    }

    fn with_source(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let context = model_operation.context();
        if projection_stopped()? {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Object(object) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: source.shape(),
            }
            .into());
        };
        let ControlFlow::Continue(revision) = validate(context, object, None)? else {
            return Ok(Projection::Stopped);
        };
        if projection_stopped()? {
            return Ok(Projection::Stopped);
        }
        let operation = |capture: &precision_wire_model::TypedFailureCapture| {
            let view = ExaminedAnalysisSource {
                context: *context,
                object,
                revision,
                capture,
                failure: RefCell::new(None),
            };
            let outcome = visitor(&view);
            if let Some(error) = view.failure.into_inner() {
                return Err(error);
            }
            if projection_stopped()? {
                return Ok(Projection::Stopped);
            }
            Ok(outcome.into())
        };
        let view_memory = context.reserve(
            1,
            (size_of::<ExaminedAnalysisSource<'_, '_>>()
                + size_of::<precision_wire_model::TypedFailureCapture>()
                + size_of::<Result<Projection, ExaminedAnalysisSourceError>>()
                + size_of::<
                    Result<
                        Projection,
                        precision_wire_model::TypedFailureBoundaryError<
                            ExaminedAnalysisSourceError,
                        >,
                    >,
                >()
                + size_of_val(&operation)
                + size_of::<precision_wire_model::ScratchGrant<'_>>()) as u64,
        );
        if projection_stopped()? {
            return Ok(Projection::Stopped);
        }
        let _view = view_memory?;
        precision_wire_model::with_typed_failure_scope(operation).map_err(|error| match error {
            precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
            precision_wire_model::TypedFailureBoundaryError::Unreported => {
                ExaminedAnalysisSourceError::UnreportedTypedFailure
            }
        })
    }
}

impl fmt::Debug for NamespacesSource<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NamespacesSource")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ExaminedAnalysisSource<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExaminedAnalysisSource")
            .finish_non_exhaustive()
    }
}

/// Streamed construction: the validated revision and the charged namespace entries are the owned analysis.
impl ::precision_wire_model::SourceConstruction for crate::ExaminedAnalysis {
    type Value = Self;

    fn construct_direct(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, ExaminedAnalysisSourceError> {
        let context = model_operation.context();
        if projection_stopped()? {
            return Ok(ControlFlow::Break(()));
        }
        let SourceNode::Object(object) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: source.shape(),
            }
            .into());
        };
        let mut target = NamespaceTarget {
            values: Vec::new(),
            charged: None,
            scope: model_operation.construction_context(),
        };
        let ControlFlow::Continue(revision) = validate(context, object, Some(&mut target))? else {
            return Ok(ControlFlow::Break(()));
        };
        let examined = Self::builder()
            .revision(revision)
            .namespaces(target.values)
            .build();
        examined.validate()?;
        if model_operation
            .retain_capacity(
                &mut target.charged,
                ExaminedAnalysisSourceError::ConstructionCapacity,
            )?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(examined))
    }
}

impl ::precision_wire_model::BufferedSourceConstruction for crate::ExaminedAnalysis {
    type Value = Self;

    fn construct_buffered(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: ::precision_wire_model::BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, ExaminedAnalysisSourceError> {
        <Self as ::precision_wire_model::SourceConstruction>::construct_direct(
            model_operation,
            source.node(),
        )
    }
}

impl ::precision_wire_model::BufferedSourceModel for crate::ExaminedAnalysis {
    type Error = ExaminedAnalysisSourceError;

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
        source: ::precision_wire_model::BufferedSource<'_>,
        visitor: &mut ::precision_wire_model::ModelVisitor<'_>,
    ) -> Result<::precision_wire_model::Projection, Self::Error> {
        <Self as ::precision_wire_model::SourceModel>::with_source(
            model_operation,
            source.node(),
            visitor,
        )
    }
}

#[cfg(test)]
mod tests;
