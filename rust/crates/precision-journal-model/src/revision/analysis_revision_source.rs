use std::error::Error;
use std::fmt;
use std::ops::ControlFlow;

use precision_binary_model::{InputIdentity, InputIdentitySourceError};
use precision_decimal_integer::DecimalSourceError;
use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, CollectionSourceError,
    ModelVisitor, Projection, SourceConstruction, SourceModel, SourceNode, SourceShape,
    SourceShapeError, visit_source_member_occurrences_in,
};

use super::{AnalysisRevision, Sequence};

/// One member of an analysis revision source refused by its own spelling or by its name.
#[derive(Debug)]
pub enum AnalysisRevisionMemberError {
    /// Original member-name projection protocol failure.
    Projection(precision_wire_model::ProjectionError),
    /// A member name outside the revision declaration.
    Unknown {
        /// Decoded byte length of the refused name.
        decoded_bytes: usize,
    },
    /// A member appears more than once.
    Duplicate {
        /// Declared member name.
        member: &'static str,
    },
    /// A sequence member is not a canonical decimal number.
    Sequence {
        /// Declared member name.
        member: &'static str,
        /// Original decimal refusal.
        source: DecimalSourceError,
    },
    /// The view is not one identity spelling.
    View(InputIdentitySourceError),
    /// The incarnation is not one identity spelling.
    Incarnation(InputIdentitySourceError),
}

/// Source failure of an analysis revision.
#[derive(Debug)]
pub enum AnalysisRevisionSourceError {
    /// The source is not an object.
    Shape(SourceShapeError),
    /// The members are not a valid, complete revision object.
    Members(CollectionSourceError<AnalysisRevisionMemberError>),
    /// A declared member is absent.
    Missing {
        /// Declared member name.
        member: &'static str,
    },
}

impl fmt::Display for AnalysisRevisionSourceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape(_) => {
                formatter.write_str("invalid analysis revision source representation")
            }
            Self::Members(_) => formatter.write_str("invalid analysis revision source members"),
            Self::Missing { member } => {
                write!(formatter, "analysis revision member {member} is absent")
            }
        }
    }
}

impl Error for AnalysisRevisionSourceError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Shape(source) => Some(source),
            Self::Members(source) => Some(source),
            Self::Missing { .. } => None,
        }
    }
}

impl fmt::Display for AnalysisRevisionMemberError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Projection(_) => {
                formatter.write_str("analysis revision member name projection failed")
            }
            Self::Unknown { decoded_bytes } => {
                write!(
                    formatter,
                    "unknown analysis revision member of {decoded_bytes} bytes"
                )
            }
            Self::Duplicate { member } => {
                write!(formatter, "analysis revision member {member} repeats")
            }
            Self::Sequence { member, .. } => write!(
                formatter,
                "analysis revision member {member} is not a sequence"
            ),
            Self::Incarnation(_) => {
                formatter.write_str("analysis revision incarnation is not an identity")
            }
            Self::View(_) => formatter.write_str("analysis revision view is not an identity"),
        }
    }
}

impl Error for AnalysisRevisionMemberError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Projection(source) => Some(source),
            Self::Unknown { .. } | Self::Duplicate { .. } => None,
            Self::Sequence { source, .. } => Some(source),
            Self::Incarnation(source) | Self::View(source) => Some(source),
        }
    }
}

const CANONICAL: &str = "canonical";
const INCARNATION: &str = "incarnation";
const DERIVED: &str = "derived";
const VIEW: &str = "view";

/// A sequence member, constructed by the sequence's own owner, so the canonical decimal spelling has one parser.
fn sequence_text(
    context: &::precision_wire_model::SourceContext<'_>,
    member: &'static str,
    node: SourceNode<'_>,
) -> Result<ControlFlow<(), Sequence>, AnalysisRevisionMemberError> {
    <Sequence as SourceConstruction>::construct_direct(
        &precision_wire_model::ModelOperation::raw(context),
        node,
    )
    .map_err(|source| AnalysisRevisionMemberError::Sequence { member, source })
}

fn incarnation_text(
    node: SourceNode<'_>,
) -> Result<ControlFlow<(), InputIdentity>, AnalysisRevisionMemberError> {
    let SourceNode::Text(text) = node else {
        return Err(AnalysisRevisionMemberError::Incarnation(
            SourceShapeError::Mismatch {
                expected: SourceShape::Text,
                found: node.shape(),
            }
            .into(),
        ));
    };
    InputIdentity::parse_source_text(text).map_err(AnalysisRevisionMemberError::Incarnation)
}

/// The view member, whose refusal names the view and not the incarnation it is written like.
fn view_text(
    node: SourceNode<'_>,
) -> Result<ControlFlow<(), InputIdentity>, AnalysisRevisionMemberError> {
    incarnation_text(node).map_err(|error| match error {
        AnalysisRevisionMemberError::Incarnation(source) => {
            AnalysisRevisionMemberError::View(source)
        }
        other => other,
    })
}

/// The revision of the four members the walk found.
fn built_revision(
    canonical: Option<Sequence>,
    incarnation: Option<InputIdentity>,
    derived: Option<Sequence>,
    view: Option<InputIdentity>,
) -> Result<AnalysisRevision, AnalysisRevisionSourceError> {
    let canonical = canonical.ok_or(AnalysisRevisionSourceError::Missing { member: CANONICAL })?;
    let incarnation = incarnation.ok_or(AnalysisRevisionSourceError::Missing {
        member: INCARNATION,
    })?;
    let derived = derived.ok_or(AnalysisRevisionSourceError::Missing { member: DERIVED })?;
    let view = view.ok_or(AnalysisRevisionSourceError::Missing { member: VIEW })?;
    Ok(AnalysisRevision::builder()
        .canonical(canonical)
        .incarnation(incarnation)
        .derived(derived)
        .view(view)
        .build())
}

impl SourceConstruction for AnalysisRevision {
    type Value = Self;

    fn construct_direct(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, AnalysisRevisionSourceError>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, AnalysisRevisionSourceError> {
        let context = operation.context();
        let projection_error =
            |source| AnalysisRevisionSourceError::Members(CollectionSourceError::Producer(source));
        if precision_wire_model::projection_checkpoint()
            .map_err(projection_error)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let SourceNode::Object(object) = source else {
            return operation
                .fail(AnalysisRevisionSourceError::Shape(
                    SourceShapeError::Mismatch {
                        expected: SourceShape::Object,
                        found: source.shape(),
                    },
                ))
                .map(|_| ControlFlow::Break(()));
        };
        let mut canonical = None;
        let mut incarnation = None;
        let mut derived = None;
        let mut view = None;
        let outcome =
            visit_source_member_occurrences_in(context, object, &mut |name, _occurrence, node| {
                macro_rules! matches_name {
                    ($expected:expr) => {
                        match name
                            .try_equals($expected)
                            .map_err(AnalysisRevisionMemberError::Projection)?
                        {
                            ControlFlow::Continue(matched) => matched,
                            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                        }
                    };
                }
                if matches_name!(CANONICAL) {
                    if canonical.is_some() {
                        return Err(AnalysisRevisionMemberError::Duplicate { member: CANONICAL });
                    }
                    let ControlFlow::Continue(value) = sequence_text(context, CANONICAL, node)?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    canonical = Some(value);
                } else if matches_name!(INCARNATION) {
                    if incarnation.is_some() {
                        return Err(AnalysisRevisionMemberError::Duplicate {
                            member: INCARNATION,
                        });
                    }
                    let ControlFlow::Continue(value) = incarnation_text(node)? else {
                        return Ok(ControlFlow::Break(()));
                    };
                    incarnation = Some(value);
                } else if matches_name!(VIEW) {
                    if view.is_some() {
                        return Err(AnalysisRevisionMemberError::Duplicate { member: VIEW });
                    }
                    let ControlFlow::Continue(value) = view_text(node)? else {
                        return Ok(ControlFlow::Break(()));
                    };
                    view = Some(value);
                } else if matches_name!(DERIVED) {
                    if derived.is_some() {
                        return Err(AnalysisRevisionMemberError::Duplicate { member: DERIVED });
                    }
                    let ControlFlow::Continue(value) = sequence_text(context, DERIVED, node)?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    derived = Some(value);
                } else {
                    return Err(AnalysisRevisionMemberError::Unknown {
                        decoded_bytes: name.utf8_len(),
                    });
                }
                Ok(ControlFlow::Continue(()))
            });
        let outcome = match outcome {
            Ok(projection) => projection,
            Err(source) => {
                return operation
                    .fail(AnalysisRevisionSourceError::Members(source))
                    .map(|_| ControlFlow::Break(()));
            }
        };
        if outcome == Projection::Stopped {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(built_revision(
            canonical,
            incarnation,
            derived,
            view,
        )?))
    }
}

impl SourceModel for AnalysisRevision {
    type Error = AnalysisRevisionSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;

        match source {
            AnalysisRevisionSourceError::Shape(_) | AnalysisRevisionSourceError::Missing { .. } => {
                SourceFailureClass::SemanticRejection
            }
            AnalysisRevisionSourceError::Members(source) => {
                source.classify(|member| match member {
                    AnalysisRevisionMemberError::Projection(_) => SourceFailureClass::Operational,
                    AnalysisRevisionMemberError::Unknown { .. }
                    | AnalysisRevisionMemberError::Duplicate { .. } => {
                        SourceFailureClass::SemanticRejection
                    }
                    AnalysisRevisionMemberError::Sequence { source, .. } => source.classify(),
                    AnalysisRevisionMemberError::View(source)
                    | AnalysisRevisionMemberError::Incarnation(source) => {
                        InputIdentity::classify_source_failure(source)
                    }
                })
            }
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            AnalysisRevisionSourceError::Members(source) => source.visit_diagnostics(
                |member, visitor| match member {
                    AnalysisRevisionMemberError::Sequence { source, .. } => {
                        source.visit_diagnostics(visitor)
                    }
                    AnalysisRevisionMemberError::View(source)
                    | AnalysisRevisionMemberError::Incarnation(source) => {
                        InputIdentity::visit_source_failure_diagnostics(source, visitor)
                    }
                    AnalysisRevisionMemberError::Projection(_)
                    | AnalysisRevisionMemberError::Unknown { .. }
                    | AnalysisRevisionMemberError::Duplicate { .. } => {
                        Ok(ControlFlow::Continue(()))
                    }
                },
                visitor,
            ),
            AnalysisRevisionSourceError::Shape(_) | AnalysisRevisionSourceError::Missing { .. } => {
                Ok(ControlFlow::Continue(()))
            }
        }
    }

    fn with_source(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

impl BufferedSourceConstruction for AnalysisRevision {
    type Value = Self;

    fn construct_buffered(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, AnalysisRevisionSourceError>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, AnalysisRevisionSourceError> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

impl BufferedSourceModel for AnalysisRevision {
    type Error = AnalysisRevisionSourceError;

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
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as BufferedSourceConstruction>::construct_buffered(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_wire_model::{ProjectionError, SourceFailureClass};

    #[test]
    fn revision_inspection_preserves_semantic_and_protocol_causes() {
        let missing = AnalysisRevisionSourceError::Missing { member: "view" };
        let protocol = AnalysisRevisionSourceError::Members(CollectionSourceError::Producer(
            ProjectionError::ZeroRoot,
        ));
        assert_eq!(
            AnalysisRevision::classify_source_failure(&missing),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            AnalysisRevision::classify_source_failure(&protocol),
            SourceFailureClass::Operational
        );
    }
}
