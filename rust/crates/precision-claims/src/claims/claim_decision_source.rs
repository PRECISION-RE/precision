//! Bounded resolution-decision validation with strict predecessor order.

use std::cell::RefCell;
use std::fmt;
use std::ops::ControlFlow;

use precision_wire_model::{
    CanonicalSequence, CanonicalSequenceError, CollectionSourceError, MemberVisitor,
    ModelProjectionError, ModelVisitor, Projection, SourceConstruction, SourceModel, SourceNode,
    SourceObject, SourceOccurrence, SourceShape, SourceShapeError, WireObject, WireText, WireValue,
    construct_model_value, project_model_value, visit_child_in, visit_source_member_occurrences_in,
    visit_source_sequence_in,
};
use thiserror::Error;

use super::claim_decision::ClaimDecision;
use super::error::ClaimDecisionError;
use crate::{ClaimId, ConflictId, ConflictMember, ExaminedAnalysis};

const CONFLICT: &str = "conflict";
const MEMBER: &str = "member";
const PREDECESSORS: &str = "predecessors";
const ANALYSIS: &str = "analysis";

/// Declared member presence bits.
const CONFLICT_RANK: u8 = 0;
const MEMBER_RANK: u8 = 1;
const PREDECESSORS_RANK: u8 = 2;
const ANALYSIS_RANK: u8 = 3;
const MEMBER_COUNT: usize = ANALYSIS_RANK as usize + 1;

/// Live predecessor-order and member-validation state with its release authority.
const VALIDATION_STATE_BYTES: u64 = (std::mem::size_of::<Seen>()
    + std::mem::size_of::<CanonicalSequence<ClaimId>>()
    + std::mem::size_of::<usize>()
    + std::mem::size_of::<precision_wire_model::ScratchGrant<'_>>())
    as u64;

/// Invalid claim-decision member name, repetition or model.
#[derive(Debug, Error)]
pub enum ClaimDecisionMemberError {
    /// Original member-name projection protocol failure.
    #[error("claim decision member name projection failed")]
    Projection(#[source] precision_wire_model::ProjectionError),
    /// A member outside the declaration.
    #[error("unknown claim decision member of {decoded_bytes} bytes")]
    Unknown {
        /// Decoded byte length of the refused name.
        decoded_bytes: usize,
    },
    /// A declared member appears more than once.
    #[error("claim decision member {member} repeats")]
    Duplicate {
        /// Declared member name.
        member: &'static str,
    },
    /// The conflict is not a valid identifier.
    #[error("claim decision conflict is invalid")]
    Conflict(#[source] <ConflictId as SourceModel>::Error),
    /// The member is not a valid conflict member.
    #[error("claim decision member is invalid")]
    Member(#[source] ModelProjectionError<<ConflictMember as SourceModel>::Error>),
    /// The predecessors are not a sequence.
    #[error("claim decision predecessors are not a sequence")]
    PredecessorsShape(#[source] SourceShapeError),
    /// A predecessor is not a valid claim identifier, or the sequence protocol failed.
    #[error("claim decision predecessors are invalid")]
    Predecessors(#[source] CollectionSourceError<<ClaimId as SourceModel>::Error>),
    /// The analysis is not a valid examined analysis.
    #[error("claim decision analysis is invalid")]
    Analysis(#[source] <ExaminedAnalysis as SourceModel>::Error),
}

/// Source failure of a claim decision.
#[derive(Debug, Error)]
pub enum ClaimDecisionSourceError {
    /// Original caller refused the validator's bounded state.
    #[error("claim decision validation state refused")]
    Scratch(#[from] precision_wire_model::ScratchRefusal),
    /// Original projection protocol failure.
    #[error("claim decision projection failed")]
    Projection(#[from] precision_wire_model::ProjectionError),
    /// A claimed typed stop did not return its original cause.
    #[error("claim decision typed stop has no returned cause")]
    UnreportedTypedFailure,
    /// The source is not an object.
    #[error("invalid claim decision source representation")]
    Shape(#[from] SourceShapeError),
    /// Invalid or repeated declared members.
    #[error("invalid claim decision members")]
    Members(#[from] CollectionSourceError<ClaimDecisionMemberError>),
    /// A required member is absent.
    #[error("claim decision member {member} is absent")]
    Missing {
        /// Declared member name.
        member: &'static str,
    },
    /// The predecessors are not in strictly increasing order.
    #[error("claim decision predecessors are out of canonical order")]
    NotCanonical(#[from] CanonicalSequenceError),
    /// The decision violates its owner rules; reported as the owned decision reports them.
    #[error("claim decision violates its owner rules")]
    Validation(#[from] ClaimDecisionError),
    /// A validated member failed while it was replayed.
    #[error("claim decision member failed while projected")]
    Projected {
        /// Disposition captured before the concrete model error is erased.
        classification: precision_wire_model::SourceFailureClass,
        /// Original model projection cause.
        #[source]
        source: precision_wire_model::SourceDiagnosticCause,
    },
    /// Original refusal while preparing a member diagnostic.
    #[error("claim decision diagnostic preparation failed")]
    DiagnosticPreparation(#[source] precision_wire_model::SourceDiagnosticPreparationError),
    /// The wire form of the decision is not a valid declaration.
    #[error("claim decision source wire form is invalid")]
    Wire(#[source] <super::claim_decision_wire::ClaimDecisionWire as SourceModel>::Error),
}

impl ClaimDecisionMemberError {
    fn visit_diagnostics(
        &mut self,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match self {
            Self::Conflict(source) => ConflictId::visit_source_failure_diagnostics(source, visitor),
            Self::Member(source) => {
                source.visit_diagnostics(ConflictMember::visit_source_failure_diagnostics, visitor)
            }
            Self::Predecessors(source) => {
                source.visit_diagnostics(ClaimId::visit_source_failure_diagnostics, visitor)
            }
            Self::Analysis(source) => {
                ExaminedAnalysis::visit_source_failure_diagnostics(source, visitor)
            }
            Self::Projection(_)
            | Self::Unknown { .. }
            | Self::Duplicate { .. }
            | Self::PredecessorsShape(_) => Ok(ControlFlow::Continue(())),
        }
    }

    fn classify(&self) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;
        match self {
            Self::Projection(_) => SourceFailureClass::Operational,
            Self::Unknown { .. } | Self::Duplicate { .. } | Self::PredecessorsShape(_) => {
                SourceFailureClass::SemanticRejection
            }
            Self::Conflict(source) => ConflictId::classify_source_failure(source),
            Self::Member(source) => source.classify(ConflictMember::classify_source_failure),
            Self::Predecessors(source) => source.classify(ClaimId::classify_source_failure),
            Self::Analysis(source) => ExaminedAnalysis::classify_source_failure(source),
        }
    }
}

impl ClaimDecisionSourceError {
    fn visit_diagnostics(
        &mut self,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match self {
            Self::Members(source) => {
                source.visit_diagnostics(ClaimDecisionMemberError::visit_diagnostics, visitor)
            }
            Self::Projected { source, .. } => source.visit_diagnostics(visitor),
            Self::Wire(source) => {
                super::claim_decision_wire::ClaimDecisionWire::visit_source_failure_diagnostics(
                    source, visitor,
                )
            }
            Self::Scratch(_)
            | Self::Projection(_)
            | Self::UnreportedTypedFailure
            | Self::Shape(_)
            | Self::Missing { .. }
            | Self::NotCanonical(_)
            | Self::Validation(_)
            | Self::DiagnosticPreparation(_) => Ok(ControlFlow::Continue(())),
        }
    }

    fn classify(&self) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;
        match self {
            Self::Scratch(_)
            | Self::Projection(_)
            | Self::UnreportedTypedFailure
            | Self::DiagnosticPreparation(_)
            | Self::Projected {
                classification: SourceFailureClass::Operational,
                ..
            } => SourceFailureClass::Operational,
            Self::Shape(_) | Self::Missing { .. } | Self::NotCanonical(_) | Self::Validation(_) => {
                SourceFailureClass::SemanticRejection
            }
            Self::Members(source) => source.classify(ClaimDecisionMemberError::classify),
            Self::Projected { .. } => SourceFailureClass::Unknown,
            Self::Wire(source) => {
                super::claim_decision_wire::ClaimDecisionWire::classify_source_failure(source)
            }
        }
    }
}

/// Presence of each declared member, by rank.
#[derive(Debug, Default)]
struct Seen(u8);

impl Seen {
    /// Marks the rank present; reports whether it already was.
    fn mark(&mut self, rank: u8) -> bool {
        let bit = 1 << rank;
        let repeated = self.0 & bit != 0;
        self.0 |= bit;
        repeated
    }

    fn has(&self, rank: u8) -> bool {
        self.0 & (1 << rank) != 0
    }
}

/// Validates declared members and strict predecessor order under the original account.
#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
fn validate(
    context: &::precision_wire_model::SourceContext<'_>,
    object: &SourceObject<'_>,
) -> Result<ControlFlow<()>, ClaimDecisionSourceError> {
    // TODO: Transfer indexed child failures to the producer before validation grants retire.
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _state_memory = context.reserve(1, VALIDATION_STATE_BYTES)?;
    let mut seen = Seen::default();
    let mut order = CanonicalSequence::new();
    let mut count = 0_usize;
    let outcome =
        visit_source_member_occurrences_in(context, object, &mut |name, occurrence, node| {
            macro_rules! matches_name {
                ($name:expr) => {
                    match name
                        .try_equals_in($name, context)
                        .map_err(ClaimDecisionMemberError::Projection)?
                    {
                        ControlFlow::Continue(matches) => matches,
                        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                    }
                };
            }
            let (member, rank) = if matches_name!(CONFLICT) {
                (CONFLICT, CONFLICT_RANK)
            } else if matches_name!(MEMBER) {
                (MEMBER, MEMBER_RANK)
            } else if matches_name!(PREDECESSORS) {
                (PREDECESSORS, PREDECESSORS_RANK)
            } else if matches_name!(ANALYSIS) {
                (ANALYSIS, ANALYSIS_RANK)
            } else {
                return Err(ClaimDecisionMemberError::Unknown {
                    decoded_bytes: name.utf8_len(),
                });
            };
            if seen.mark(rank) {
                return Err(ClaimDecisionMemberError::Duplicate { member });
            }
            match rank {
                CONFLICT_RANK => {
                    let projection = <ConflictId as SourceModel>::with_source(
                        &precision_wire_model::ModelOperation::raw(context),
                        node,
                        &mut |_| ControlFlow::Continue(()),
                    )
                    .map_err(ClaimDecisionMemberError::Conflict)?;
                    if projection == Projection::Stopped {
                        return Ok(ControlFlow::Break(()));
                    }
                }
                MEMBER_RANK if !matches!(node, SourceNode::Null) => {
                    if construct_model_value::<ConflictMember, _>(context, &occurrence)
                        .map_err(ClaimDecisionMemberError::Member)?
                        .is_break()
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                }
                PREDECESSORS_RANK => {
                    let SourceNode::Sequence(sequence) = node else {
                        return Err(ClaimDecisionMemberError::PredecessorsShape(
                            SourceShapeError::Mismatch {
                                expected: SourceShape::Sequence,
                                found: node.shape(),
                            },
                        ));
                    };
                    let projection = visit_source_sequence_in(context, sequence, &mut |element| {
                        let ControlFlow::Continue(id) =
                            <ClaimId as SourceConstruction>::construct_direct(
                                &precision_wire_model::ModelOperation::raw(context),
                                element,
                            )?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        order.admit(id);
                        count += 1;
                        Ok::<_, <ClaimId as SourceModel>::Error>(ControlFlow::Continue(()))
                    })
                    .map_err(ClaimDecisionMemberError::Predecessors)?;
                    if projection == Projection::Stopped {
                        return Ok(ControlFlow::Break(()));
                    }
                }
                ANALYSIS_RANK if !matches!(node, SourceNode::Null) => {
                    let projection = <ExaminedAnalysis as SourceModel>::with_source(
                        &precision_wire_model::ModelOperation::raw(context),
                        node,
                        &mut |_| ControlFlow::Continue(()),
                    )
                    .map_err(ClaimDecisionMemberError::Analysis)?;
                    if projection == Projection::Stopped {
                        return Ok(ControlFlow::Break(()));
                    }
                }
                _ => {}
            }
            Ok(ControlFlow::Continue(()))
        })
        .map_err(ClaimDecisionSourceError::Members)?;
    if outcome == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    if !seen.has(CONFLICT_RANK) {
        return Err(ClaimDecisionSourceError::Missing { member: CONFLICT });
    }
    if !seen.has(PREDECESSORS_RANK) {
        return Err(ClaimDecisionSourceError::Missing {
            member: PREDECESSORS,
        });
    }
    order.finish()?;
    if count == 0 {
        return Err(ClaimDecisionError::EmptyPredecessors.into());
    }
    Ok(ControlFlow::Continue(()))
}

struct DecisionDiagnosticState<'a> {
    capture: &'a precision_wire_model::TypedFailureCapture,
    failure: &'a RefCell<Option<ClaimDecisionSourceError>>,
}

fn select_decision_preparation(
    state: &mut DecisionDiagnosticState<'_>,
    source: precision_wire_model::SourceDiagnosticPreparationError,
) {
    state.capture.retain_failure(
        state.failure,
        || ClaimDecisionSourceError::DiagnosticPreparation(source),
        ClaimDecisionSourceError::Projection,
    );
}

fn check_decision_preparation(state: &mut DecisionDiagnosticState<'_>) -> ControlFlow<()> {
    match precision_wire_model::projection_checkpoint() {
        Ok(flow) => flow,
        Err(source) => {
            state.capture.retain_failure(
                state.failure,
                || ClaimDecisionSourceError::Projection(source),
                ClaimDecisionSourceError::Projection,
            );
            ControlFlow::Break(())
        }
    }
}

fn visit_decision_model_failure<T: SourceModel>(
    source: &mut ModelProjectionError<T::Error>,
    visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
    source.visit_diagnostics(T::visit_source_failure_diagnostics, visitor)
}

#[expect(
    clippy::expect_used,
    reason = "the diagnostic is taken once, by the failure that selects it"
)]
fn project_decision_model<T: SourceModel>(
    context: &precision_wire_model::SourceContext<'_>,
    occurrence: &SourceOccurrence<'_>,
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &RefCell<Option<ClaimDecisionSourceError>>,
    visitor: &mut impl FnMut(&dyn WireValue) -> ControlFlow<()>,
) -> ControlFlow<()>
where
    T::Error: std::error::Error + Send + Sync + 'static,
{
    type Preparation<T> = precision_wire_model::SourceDiagnosticPreparation<
        ModelProjectionError<<T as SourceModel>::Error>,
    >;
    // TODO: Account for the caller's preparation, result and release handoff under the original source owner.
    let mut state = DecisionDiagnosticState { capture, failure };
    if check_decision_preparation(&mut state).is_break() {
        return ControlFlow::Break(());
    }
    let bytes = match Preparation::<T>::bootstrap_bytes::<DecisionDiagnosticState<'_>>() {
        Ok(bytes) => bytes,
        Err(source) => {
            capture.retain_failure(
                failure,
                || ClaimDecisionSourceError::Projection(source),
                ClaimDecisionSourceError::Projection,
            );
            return ControlFlow::Break(());
        }
    };
    let bootstrap = match context.reserve(1, bytes) {
        Ok(grant) => grant,
        Err(source) => {
            capture.retain_failure(
                failure,
                || ClaimDecisionSourceError::Scratch(source),
                ClaimDecisionSourceError::Projection,
            );
            return ControlFlow::Break(());
        }
    };
    let Some(preparation) = Preparation::<T>::prepare_with(
        context,
        visit_decision_model_failure::<T>,
        &mut state,
        select_decision_preparation,
        check_decision_preparation,
    ) else {
        return ControlFlow::Break(());
    };
    if check_decision_preparation(&mut state).is_break() {
        return ControlFlow::Break(());
    }
    let mut preparation = Some(preparation);
    let projected = project_model_value::<T, _>(context, occurrence, visitor);
    let outcome = match projected {
        Ok(Projection::Completed) => ControlFlow::Continue(()),
        Ok(Projection::Stopped) => ControlFlow::Break(()),
        Err(source) => {
            capture.retain_failure(
                failure,
                || {
                    let classification = source.classify(T::classify_source_failure);
                    ClaimDecisionSourceError::Projected {
                        classification,
                        source: preparation
                            .take()
                            .expect("prepared decision diagnostic")
                            .retain(source),
                    }
                },
                ClaimDecisionSourceError::Projection,
            );
            ControlFlow::Break(())
        }
    };
    drop(preparation);
    drop(bootstrap);
    if check_decision_preparation(&mut state).is_break() {
        ControlFlow::Break(())
    } else {
        outcome
    }
}

/// Bytes of the support attempt of a member: its replies, and the callback the model is entered with.
fn decision_support_bytes() -> Result<u64, precision_wire_model::ProjectionError> {
    let replies = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Result<(u64, u64), precision_wire_model::ProjectionError>>(),
                size_of::<(u64, u64)>(),
                size_of::<
                    Result<
                        precision_wire_model::ScratchGrant<'_>,
                        precision_wire_model::ScratchRefusal,
                    >,
                >(),
                size_of::<precision_wire_model::ScratchGrant<'_>>(),
                size_of::<u64>(),
                size_of::<u64>(),
            ],
        )
    }?;
    precision_wire_model::checked_workspace_size(replies, &[size_of_val(&decision_member_callback)])
}

/// Retains what refused the preparation of a member, and stops.
fn refused(
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &RefCell<Option<ClaimDecisionSourceError>>,
    error: ClaimDecisionSourceError,
) -> ControlFlow<()> {
    capture.retain_failure(failure, || error, ClaimDecisionSourceError::Projection);
    ControlFlow::Break(())
}

/// Projects one validated member under its declared name; an absent member is omitted, as the owned record omits it.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every member of the decision shares this result type"
)]
fn project_member<T: SourceModel>(
    context: &::precision_wire_model::SourceContext<'_>,
    occurrence: &SourceOccurrence<'_>,
    name: &'static str,
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &RefCell<Option<ClaimDecisionSourceError>>,
    visitor: &mut MemberVisitor<'_>,
) -> Result<ControlFlow<()>, ClaimDecisionSourceError>
where
    T::Error: std::error::Error + Send + Sync + 'static,
{
    // TODO: Admit the caller's support attempt, nested child visitor and returned result.
    let mut state = DecisionDiagnosticState { capture, failure };
    if check_decision_preparation(&mut state).is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let support_bytes = match decision_support_bytes() {
        Ok(bytes) => bytes,
        Err(source) => {
            return Ok(refused(
                capture,
                failure,
                ClaimDecisionSourceError::Projection(source),
            ));
        }
    };
    let support = match context.reserve(1, support_bytes) {
        Ok(grant) => grant,
        Err(source) => {
            return Ok(refused(
                capture,
                failure,
                ClaimDecisionSourceError::Scratch(source),
            ));
        }
    };
    if check_decision_preparation(&mut state).is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let (resident_bytes, setup_bytes) =
        match super::model_callback_preparation::sizes::<_, &dyn WireValue, ControlFlow<()>, _, _>(
            decision_member_callback,
        ) {
            Ok(bytes) => bytes,
            Err(source) => {
                return Ok(refused(
                    capture,
                    failure,
                    ClaimDecisionSourceError::Projection(source),
                ));
            }
        };
    let resident = match context.reserve(1, resident_bytes) {
        Ok(grant) => grant,
        Err(source) => {
            return Ok(refused(
                capture,
                failure,
                ClaimDecisionSourceError::Scratch(source),
            ));
        }
    };
    if check_decision_preparation(&mut state).is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let setup = match context.reserve(1, setup_bytes) {
        Ok(grant) => grant,
        Err(source) => {
            return Ok(refused(
                capture,
                failure,
                ClaimDecisionSourceError::Scratch(source),
            ));
        }
    };
    if check_decision_preparation(&mut state).is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut flow = ControlFlow::Continue(());
    let projected = {
        let constructor: fn(_) -> _ = decision_member_callback;
        let mut callback = constructor((context, name, visitor, &mut flow));
        drop(setup);
        if check_decision_preparation(&mut state).is_break() {
            return Ok(ControlFlow::Break(()));
        }
        drop(support);
        if check_decision_preparation(&mut state).is_break() {
            return Ok(ControlFlow::Break(()));
        }
        project_decision_model::<T>(context, occurrence, capture, failure, &mut callback)
    };
    drop(resident);
    if check_decision_preparation(&mut state).is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(if projected.is_break() {
        ControlFlow::Break(())
    } else {
        flow
    })
}

fn decision_member_callback<'call, 'account: 'call, 'visitor: 'call>(
    (context, name, visitor, flow): (
        &'call precision_wire_model::SourceContext<'account>,
        &'static str,
        &'call mut MemberVisitor<'visitor>,
        &'call mut ControlFlow<()>,
    ),
) -> impl FnMut(&dyn WireValue) -> ControlFlow<()> + 'call {
    move |view| {
        *flow = visit_child_in(context, view, &mut |child| {
            visitor(WireText::Utf8(name), child)
        });
        *flow
    }
}

/// Validated decision members replayed in source order.
struct ClaimDecisionSource<'source, 'scope> {
    context: ::precision_wire_model::SourceContext<'source>,
    object: &'source SourceObject<'source>,
    capture: &'scope precision_wire_model::TypedFailureCapture,
    failure: RefCell<Option<ClaimDecisionSourceError>>,
    membership: [std::cell::Cell<Option<bool>>; MEMBER_COUNT],
}

impl ClaimDecisionSource<'_, '_> {
    fn represented_member<T: SourceModel>(
        &self,
        occurrence: &SourceOccurrence<'_>,
        name: &'static str,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()>
    where
        T::Error: std::error::Error + Send + Sync + 'static,
    {
        precision_wire_model::visit_represented_value(
            &self.context,
            WireText::Utf8(name),
            self.capture,
            &self.failure,
            ClaimDecisionSourceError::Projection,
            ClaimDecisionSourceError::Scratch,
            |root| {
                project_decision_model::<T>(
                    &self.context,
                    occurrence,
                    self.capture,
                    &self.failure,
                    &mut |view| visit_child_in(&self.context, view, root),
                )
            },
            visitor,
        )
    }
}

impl fmt::Debug for ClaimDecisionSource<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaimDecisionSource")
            .finish_non_exhaustive()
    }
}

impl WireValue for ClaimDecisionSource<'_, '_> {
    fn visit_root(&self, visitor: &mut precision_wire_model::NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(precision_wire_model::WireNode::Object(self))
    }
}

impl WireObject for ClaimDecisionSource<'_, '_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        let projected =
            visit_source_member_occurrences_in(&self.context, self.object, &mut |name,
                                                                                 occurrence,
                                                                                 node|
             -> Result<
                ControlFlow<()>,
                ClaimDecisionMemberError,
            > {
                // An absent member is omitted: an explicit null is the same as no member.
                let absent = matches!(node, SourceNode::Null);
                macro_rules! matches_name {
                    ($name:expr) => {
                        match name
                            .try_equals_in($name, &self.context)
                            .map_err(ClaimDecisionMemberError::Projection)?
                        {
                            ControlFlow::Continue(matches) => matches,
                            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                        }
                    };
                }
                let projected = if matches_name!(CONFLICT) {
                    project_member::<ConflictId>(
                        &self.context,
                        &occurrence,
                        CONFLICT,
                        self.capture,
                        &self.failure,
                        visitor,
                    )
                } else if matches_name!(MEMBER) {
                    if absent {
                        return Ok(ControlFlow::Continue(()));
                    }
                    project_member::<ConflictMember>(
                        &self.context,
                        &occurrence,
                        MEMBER,
                        self.capture,
                        &self.failure,
                        visitor,
                    )
                } else if matches_name!(PREDECESSORS) {
                    project_member::<Vec<ClaimId>>(
                        &self.context,
                        &occurrence,
                        PREDECESSORS,
                        self.capture,
                        &self.failure,
                        visitor,
                    )
                } else if matches_name!(ANALYSIS) {
                    if absent {
                        return Ok(ControlFlow::Continue(()));
                    }
                    project_member::<ExaminedAnalysis>(
                        &self.context,
                        &occurrence,
                        ANALYSIS,
                        self.capture,
                        &self.failure,
                        visitor,
                    )
                } else {
                    return Err(ClaimDecisionMemberError::Unknown {
                        decoded_bytes: name.utf8_len(),
                    });
                };
                match projected {
                    Ok(flow) => Ok(flow),
                    Err(error) => {
                        self.capture.retain_failure(
                            &self.failure,
                            || error,
                            ClaimDecisionSourceError::Projection,
                        );
                        Ok(ControlFlow::Break(()))
                    }
                }
            });
        match projected {
            Ok(Projection::Completed) => ControlFlow::Continue(()),
            Ok(Projection::Stopped) => ControlFlow::Break(()),
            Err(error) => {
                self.capture.retain_failure(
                    &self.failure,
                    || ClaimDecisionSourceError::Members(error),
                    ClaimDecisionSourceError::Projection,
                );
                ControlFlow::Break(())
            }
        }
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "every member rank is below the member count"
    )]
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        let projected = visit_source_member_occurrences_in(
            &self.context,
            self.object,
            &mut |name, occurrence, node| {
                macro_rules! matches_name {
                    ($name:expr) => {
                        match name
                            .try_equals_in($name, &self.context)
                            .map_err(ClaimDecisionMemberError::Projection)?
                        {
                            ControlFlow::Continue(matches) => matches,
                            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                        }
                    };
                }
                let (rank, required) = if matches_name!(CONFLICT) {
                    (CONFLICT_RANK, true)
                } else if matches_name!(MEMBER) {
                    (MEMBER_RANK, false)
                } else if matches_name!(PREDECESSORS) {
                    (PREDECESSORS_RANK, true)
                } else if matches_name!(ANALYSIS) {
                    (ANALYSIS_RANK, false)
                } else {
                    return Err(ClaimDecisionMemberError::Unknown {
                        decoded_bytes: name.utf8_len(),
                    });
                };
                let slot = &self.membership[usize::from(rank)];
                let included = if let Some(included) = slot.get() {
                    included
                } else {
                    let included = required || !matches!(node, SourceNode::Null);
                    slot.set(Some(included));
                    included
                };
                if !included {
                    return Ok(ControlFlow::Continue(()));
                }
                let outcome = match rank {
                    CONFLICT_RANK => {
                        self.represented_member::<ConflictId>(&occurrence, CONFLICT, visitor)
                    }
                    MEMBER_RANK => {
                        self.represented_member::<ConflictMember>(&occurrence, MEMBER, visitor)
                    }
                    PREDECESSORS_RANK => {
                        self.represented_member::<Vec<ClaimId>>(&occurrence, PREDECESSORS, visitor)
                    }
                    _ => {
                        self.represented_member::<ExaminedAnalysis>(&occurrence, ANALYSIS, visitor)
                    }
                };
                Ok::<_, ClaimDecisionMemberError>(outcome)
            },
        );
        match projected {
            Ok(Projection::Completed) => ControlFlow::Continue(()),
            Ok(Projection::Stopped) => ControlFlow::Break(()),
            Err(error) => {
                self.capture.retain_failure(
                    &self.failure,
                    || ClaimDecisionSourceError::Members(error),
                    ClaimDecisionSourceError::Projection,
                );
                ControlFlow::Break(())
            }
        }
    }
}

impl SourceModel for ClaimDecision {
    type Error = ClaimDecisionSourceError;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let context = operation.context();
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Object(object) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: source.shape(),
            }
            .into());
        };
        // TODO: Transfer validation failure before its last raw reservation retires.
        if validate(context, object)?.is_break() {
            return Ok(Projection::Stopped);
        }
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let visit = |capture: &precision_wire_model::TypedFailureCapture| {
            let view = ClaimDecisionSource {
                context: *context,
                object,
                capture,
                failure: RefCell::new(None),
                membership: [const { std::cell::Cell::new(None) }; MEMBER_COUNT],
            };
            let outcome = visitor(&view);
            if let Some(error) = view.failure.into_inner() {
                return Err(error);
            }
            if precision_wire_model::projection_checkpoint()?.is_break() {
                return Ok(Projection::Stopped);
            }
            Ok(outcome.into())
        };
        let view = context.reserve(
            1,
            (size_of::<ClaimDecisionSource<'_, '_>>()
                + size_of::<precision_wire_model::TypedFailureCapture>()
                + size_of::<Result<Projection, ClaimDecisionSourceError>>()
                + size_of::<
                    Result<
                        Projection,
                        precision_wire_model::TypedFailureBoundaryError<ClaimDecisionSourceError>,
                    >,
                >()
                + size_of_val(&visit)
                + size_of::<precision_wire_model::ScratchGrant<'_>>()) as u64,
        )?;
        // TODO: Admit operation, invocation and returned-result custody before this scope.
        let outcome =
            precision_wire_model::with_typed_failure_scope(visit).map_err(|error| match error {
                precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
                precision_wire_model::TypedFailureBoundaryError::Unreported => {
                    ClaimDecisionSourceError::UnreportedTypedFailure
                }
            });
        let outcome = match outcome {
            Err(source) => operation.fail(source).map(|_| Projection::Stopped),
            outcome => outcome,
        };
        drop(view);
        if outcome.is_ok() && precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        outcome
    }
}

/// Owned construction through the validated decision wire form.
impl precision_wire_model::SourceConstruction for ClaimDecision {
    type Value = Self;

    fn construct_direct(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ClaimDecisionSourceError>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, ClaimDecisionSourceError> {
        let context = operation.context();
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let SourceNode::Object(object) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: source.shape(),
            }
            .into());
        };
        if validate(context, object)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // TODO: Admit deferred child mapping and returned-result custody before construction.
        let ControlFlow::Continue(wire) = operation.with_child(ClaimDecisionSourceError::Wire, |child|
            <super::claim_decision_wire::ClaimDecisionWire as precision_wire_model::SourceConstruction>::construct_direct(child, source)
        )? else {
            return Ok(ControlFlow::Break(()));
        };
        // TODO: Preserve the semantic failure across construction cleanup and its original admission.
        match ClaimDecision::try_from(wire) {
            Ok(value) => Ok(ControlFlow::Continue(value)),
            Err(source) => operation
                .fail(source.into())
                .map(|_| ControlFlow::Break(())),
        }
    }
}

impl precision_wire_model::BufferedSourceConstruction for ClaimDecision {
    type Value = Self;

    fn construct_buffered(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ClaimDecisionSourceError>,
        source: precision_wire_model::BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, ClaimDecisionSourceError> {
        <Self as precision_wire_model::SourceConstruction>::construct_direct(
            operation,
            source.node(),
        )
    }
}

impl precision_wire_model::BufferedSourceModel for ClaimDecision {
    type Error = ClaimDecisionSourceError;

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut ::precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        <Self as SourceModel>::with_source(operation, source.node(), visitor)
    }
}

#[cfg(test)]
mod tests;
