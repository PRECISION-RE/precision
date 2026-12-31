//! Untagged element source: the address form is tried first, the type form second (first success).

use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_types::TypeId;
use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, CollectionSourceError,
    ModelVisitor, Projection, SourceConstruction, SourceContext, SourceModel, SourceNode,
    SourceShape, SourceShapeError, visit_source_member_occurrences_in,
};
use thiserror::Error;

use super::AddressElement;
use super::Element;

const TYPE_ID: &str = "type_id";

/// One member of a type element refused by its name, its repetition or its identifier.
#[derive(Debug, Error)]
enum ElementTypeMemberError {
    /// Original member-name projection protocol failure.
    #[error("type element member name projection failed")]
    Projection(#[source] precision_wire_model::ProjectionError),
    /// A member outside the type element declaration.
    #[error("unknown type element member")]
    Unknown,
    /// The type identifier repeats.
    #[error("type element identifier repeats")]
    Duplicate,
    /// The identifier is not one identity spelling.
    #[error("type element identifier is invalid")]
    TypeId(#[source] precision_binary_model::InputIdentitySourceError),
}

/// Source failure of a type element.
#[derive(Debug, Error)]
enum ElementTypeSourceError {
    /// The source is not an object.
    #[error("invalid type element source representation")]
    Shape(#[from] SourceShapeError),
    /// The members are not one valid type identifier.
    #[error("invalid type element members")]
    Members(#[from] CollectionSourceError<ElementTypeMemberError>),
    /// The type identifier is absent.
    #[error("type element identifier is absent")]
    Missing,
}

/// Source failure of an element: both untagged forms refused.
#[derive(Debug, Error)]
pub enum ElementSourceError {
    /// Original projection protocol failure.
    #[error("element source projection failed")]
    Projection(#[from] precision_wire_model::ProjectionError),
    /// Original refusal while preparing an alternative diagnostic.
    #[error("element diagnostic preparation failed")]
    DiagnosticPreparation(#[source] precision_wire_model::SourceDiagnosticPreparationError),
    /// Neither the address form nor the type form accepts the source.
    #[error("element matches neither the address form nor the type form")]
    Neither {
        /// Refusal of the address form.
        address: precision_wire_model::SourceDiagnosticCause,
        /// Refusal of the type form.
        element_type: precision_wire_model::SourceDiagnosticCause,
        /// Disposition captured from the original address model before erasure.
        address_class: precision_wire_model::SourceFailureClass,
        /// Disposition captured from the original type model before erasure.
        type_class: precision_wire_model::SourceFailureClass,
    },
}

impl ElementTypeSourceError {
    fn visit_diagnostics(
        &mut self,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match self {
            Self::Shape(_) | Self::Missing => Ok(ControlFlow::Continue(())),
            Self::Members(source) => source.visit_diagnostics(
                |member, visitor| match member {
                    ElementTypeMemberError::TypeId(source) => {
                        InputIdentity::visit_source_failure_diagnostics(source, visitor)
                    }
                    ElementTypeMemberError::Projection(_)
                    | ElementTypeMemberError::Unknown
                    | ElementTypeMemberError::Duplicate => Ok(ControlFlow::Continue(())),
                },
                visitor,
            ),
        }
    }

    fn classify(&self) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;
        match self {
            Self::Shape(_) | Self::Missing => SourceFailureClass::SemanticRejection,
            Self::Members(source) => source.classify(|member| match member {
                ElementTypeMemberError::Projection(_) => SourceFailureClass::Operational,
                ElementTypeMemberError::Unknown | ElementTypeMemberError::Duplicate => {
                    SourceFailureClass::SemanticRejection
                }
                ElementTypeMemberError::TypeId(source) => {
                    InputIdentity::classify_source_failure(source)
                }
            }),
        }
    }
}

impl ElementSourceError {
    fn visit_diagnostics(
        &mut self,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match self {
            Self::Projection(_) | Self::DiagnosticPreparation(_) => Ok(ControlFlow::Continue(())),
            Self::Neither {
                address,
                element_type,
                ..
            } => {
                if address.visit_diagnostics(visitor)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                element_type.visit_diagnostics(visitor)
            }
        }
    }

    fn classify(&self) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;
        match self {
            Self::Projection(_) | Self::DiagnosticPreparation(_) => SourceFailureClass::Operational,
            Self::Neither {
                address_class,
                type_class,
                ..
            } => address_class.alternatives(*type_class),
        }
    }
}

/// Validates the declared type form and returns its identifier.
fn type_form(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), TypeId>, ElementTypeSourceError> {
    let SourceNode::Object(object) = source else {
        return Err(SourceShapeError::Mismatch {
            expected: SourceShape::Object,
            found: source.shape(),
        }
        .into());
    };
    let mut type_id = None;
    let outcome =
        visit_source_member_occurrences_in(context, object, &mut |name, _occurrence, node| {
            let ControlFlow::Continue(matches) = name
                .try_equals_in(TYPE_ID, context)
                .map_err(ElementTypeMemberError::Projection)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if !matches {
                return Err(ElementTypeMemberError::Unknown);
            }
            if type_id.is_some() {
                return Err(ElementTypeMemberError::Duplicate);
            }
            let SourceNode::Text(text) = node else {
                return Err(ElementTypeMemberError::TypeId(
                    SourceShapeError::Mismatch {
                        expected: SourceShape::Text,
                        found: node.shape(),
                    }
                    .into(),
                ));
            };
            let ControlFlow::Continue(identity) =
                InputIdentity::parse_source_text_in(text, context)
                    .map_err(ElementTypeMemberError::TypeId)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            type_id = Some(TypeId::from_digest(*identity.digest()));
            Ok(ControlFlow::Continue(()))
        })?;
    if outcome == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    type_id
        .map(ControlFlow::Continue)
        .ok_or(ElementTypeSourceError::Missing)
}

struct ElementDiagnosticState<'a> {
    capture: &'a precision_wire_model::TypedFailureCapture,
    failure: &'a std::cell::RefCell<Option<ElementSourceError>>,
}

fn select_element_preparation(
    state: &mut ElementDiagnosticState<'_>,
    source: precision_wire_model::SourceDiagnosticPreparationError,
) {
    state.capture.retain_failure(
        state.failure,
        || ElementSourceError::DiagnosticPreparation(source),
        ElementSourceError::Projection,
    );
}

fn check_element_preparation(state: &mut ElementDiagnosticState<'_>) -> ControlFlow<()> {
    match precision_wire_model::projection_checkpoint() {
        Ok(flow) => flow,
        Err(source) => {
            state.capture.retain_failure(
                state.failure,
                || ElementSourceError::Projection(source),
                ElementSourceError::Projection,
            );
            ControlFlow::Break(())
        }
    }
}

fn element_preparation_stop(
    failure: &std::cell::RefCell<Option<ElementSourceError>>,
) -> Result<ControlFlow<(), Element>, ElementSourceError> {
    match failure.borrow_mut().take() {
        Some(source) => Err(source),
        None => Ok(ControlFlow::Break(())),
    }
}

fn prepare_element_diagnostic<'account, E: std::error::Error + Send + Sync + 'static>(
    context: &SourceContext<'account>,
    state: &mut ElementDiagnosticState<'_>,
    traversal: precision_wire_model::SourceDiagnosticTraversal<E>,
) -> Option<(
    precision_wire_model::SourceDiagnosticPreparation<E>,
    precision_wire_model::ScratchGrant<'account>,
)> {
    // TODO: Complete caller, alternative-result and release-reentry ownership.
    let bytes = match precision_wire_model::SourceDiagnosticPreparation::<E>::bootstrap_bytes::<
        ElementDiagnosticState<'_>,
    >() {
        Ok(bytes) => bytes,
        Err(source) => {
            state.capture.retain_failure(
                state.failure,
                || ElementSourceError::Projection(source),
                ElementSourceError::Projection,
            );
            return None;
        }
    };
    let bootstrap = match context.reserve(1, bytes) {
        Ok(grant) => grant,
        Err(source) => {
            state.capture.retain_failure(
                state.failure,
                || ElementSourceError::Projection(source.into()),
                ElementSourceError::Projection,
            );
            return None;
        }
    };
    if check_element_preparation(state).is_break() {
        return None;
    }
    let preparation = precision_wire_model::SourceDiagnosticPreparation::<E>::prepare_with(
        context,
        traversal,
        state,
        select_element_preparation,
        check_element_preparation,
    );
    preparation.map(|preparation| (preparation, bootstrap))
}

/// Gives a failed construction to the reporter that owns it, releasing the retained bootstrap after it.
#[expect(clippy::unreachable, reason = "a transferred failure never continues")]
fn transfer_failure<T>(
    model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, ElementSourceError>,
    outcome: Result<ControlFlow<(), T>, ElementSourceError>,
    retained_bootstrap: Option<precision_wire_model::ScratchGrant<'_>>,
) -> Result<ControlFlow<(), T>, ElementSourceError> {
    let Err(source) = outcome else {
        return outcome;
    };
    match model_operation.fail(source) {
        Ok(ControlFlow::Break(())) => {
            drop(retained_bootstrap);
            Ok(ControlFlow::Break(()))
        }
        Ok(ControlFlow::Continue(())) => unreachable!("selected model failure continued"),
        Err(source) => precision_wire_model::with_typed_failure_scope(|capture| {
            let outcome = match capture.capture() {
                Ok(true) => Err(source),
                Ok(false) => Ok(ControlFlow::Break(())),
                Err(prior) => Err(ElementSourceError::Projection(prior)),
            };
            drop(retained_bootstrap);
            outcome
        })
        .map_err(|error| match error {
            precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
            precision_wire_model::TypedFailureBoundaryError::Unreported => {
                ElementSourceError::Projection(
                    precision_wire_model::ProjectionError::UnreportedTypedFailure,
                )
            }
        }),
    }
}

impl SourceConstruction for Element {
    type Value = Self;

    /// Constructs the element from its address form, or from its type form when the address form refuses it.
    fn construct_direct(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, ElementSourceError> {
        let context = model_operation.context();
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut retained_bootstrap = None;
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let failure = std::cell::RefCell::new(None);
            let mut state = ElementDiagnosticState {
                capture,
                failure: &failure,
            };
            let Some((address_preparation, address_bootstrap)) = prepare_element_diagnostic(
                context,
                &mut state,
                AddressElement::visit_source_failure_diagnostics,
            ) else {
                return element_preparation_stop(&failure);
            };
            if check_element_preparation(&mut state).is_break() {
                return element_preparation_stop(&failure);
            }
            // TODO: Transfer each alternative's selected cause through its construction and release scopes.
            let address = match <AddressElement as SourceConstruction>::construct_direct(
                &precision_wire_model::ModelOperation::raw(context),
                source,
            ) {
                Ok(ControlFlow::Continue(element)) => {
                    drop(address_preparation);
                    drop(address_bootstrap);
                    if check_element_preparation(&mut state).is_break() {
                        return element_preparation_stop(&failure);
                    }
                    return Ok(ControlFlow::Continue(Self::Address(element)));
                }
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Err(address) => address,
            };
            let address_class = AddressElement::classify_source_failure(&address);
            let address = address_preparation.retain(address);
            drop(address_bootstrap);
            if check_element_preparation(&mut state).is_break() {
                return element_preparation_stop(&failure);
            }
            let Some((type_preparation, type_bootstrap)) = prepare_element_diagnostic(
                context,
                &mut state,
                ElementTypeSourceError::visit_diagnostics,
            ) else {
                return element_preparation_stop(&failure);
            };
            if check_element_preparation(&mut state).is_break() {
                return element_preparation_stop(&failure);
            }
            match type_form(context, source) {
                Ok(type_id) => {
                    drop(type_preparation);
                    drop(type_bootstrap);
                    drop(address);
                    if check_element_preparation(&mut state).is_break() {
                        return element_preparation_stop(&failure);
                    }
                    Ok(type_id.map_continue(|type_id| Self::Type { type_id }))
                }
                Err(element_type) => match capture.capture() {
                    Ok(true) => {
                        let type_class = element_type.classify();
                        let element_type = type_preparation.retain(element_type);
                        let failure = ElementSourceError::Neither {
                            address,
                            element_type,
                            address_class,
                            type_class,
                        };
                        retained_bootstrap = Some(type_bootstrap);
                        Err(failure)
                    }
                    Ok(false) => Ok(ControlFlow::Break(())),
                    Err(source) => Err(ElementSourceError::Projection(source)),
                },
            }
        })
        .map_err(|error| match error {
            precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
            precision_wire_model::TypedFailureBoundaryError::Unreported => {
                ElementSourceError::Projection(
                    precision_wire_model::ProjectionError::UnreportedTypedFailure,
                )
            }
        });
        transfer_failure(model_operation, outcome, retained_bootstrap)
    }
}

impl SourceModel for Element {
    type Error = ElementSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn with_source(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as SourceConstruction>::construct_direct(model_operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

impl BufferedSourceConstruction for Element {
    type Value = Self;

    fn construct_buffered(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, ElementSourceError> {
        <Self as SourceConstruction>::construct_direct(model_operation, source.node())
    }
}

impl BufferedSourceModel for Element {
    type Error = ElementSourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn with_buffered_source(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as BufferedSourceConstruction>::construct_buffered(model_operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::address_element::AddressElementSourceError;
    use precision_wire_model::ObjectModelError;

    fn fixture_cause<E: std::error::Error + Send + Sync + 'static>(
        source: E,
        traversal: precision_wire_model::SourceDiagnosticTraversal<E>,
    ) -> precision_wire_model::SourceDiagnosticCause {
        fn select(
            slot: &mut Option<precision_wire_model::SourceDiagnosticPreparationError>,
            source: precision_wire_model::SourceDiagnosticPreparationError,
        ) {
            *slot = Some(source);
        }
        fn proceed(
            _: &mut Option<precision_wire_model::SourceDiagnosticPreparationError>,
        ) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
        let mut failure = None;
        let preparation = precision_wire_model::SourceDiagnosticPreparation::prepare_with(
            &SourceContext::refusing(),
            traversal,
            &mut failure,
            select,
            proceed,
        )
        .unwrap();
        assert!(failure.is_none());
        preparation.retain(source)
    }

    fn fixture_neither(
        address: ObjectModelError<AddressElementSourceError>,
        element_type: ElementTypeSourceError,
    ) -> ElementSourceError {
        let address_class = AddressElement::classify_source_failure(&address);
        let type_class = element_type.classify();
        ElementSourceError::Neither {
            address: fixture_cause(address, AddressElement::visit_source_failure_diagnostics),
            element_type: fixture_cause(element_type, ElementTypeSourceError::visit_diagnostics),
            address_class,
            type_class,
        }
    }

    #[test]
    fn both_untagged_failures_are_inspected_without_losing_the_pair() {
        use precision_wire_model::{ScratchRefusal, SourceFailureClass};

        let address_failure = fixture_neither(
            ObjectModelError::Scratch(ScratchRefusal),
            ElementTypeSourceError::Missing,
        );
        assert_eq!(
            Element::classify_source_failure(&address_failure),
            SourceFailureClass::Operational
        );
        let ElementSourceError::Neither {
            address,
            element_type,
            ..
        } = address_failure
        else {
            panic!("both alternatives")
        };
        assert!(matches!(
            std::error::Error::source(&address)
                .unwrap()
                .downcast_ref::<ObjectModelError<AddressElementSourceError>>(),
            Some(ObjectModelError::Scratch(_))
        ));
        assert!(matches!(
            std::error::Error::source(&element_type)
                .unwrap()
                .downcast_ref::<ElementTypeSourceError>(),
            Some(ElementTypeSourceError::Missing)
        ));

        let type_failure = fixture_neither(
            ObjectModelError::Shape(SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: SourceShape::Null,
            }),
            ElementTypeSourceError::Members(CollectionSourceError::Producer(
                precision_wire_model::ProjectionError::WorkspaceSizeOverflow,
            )),
        );
        assert_eq!(
            Element::classify_source_failure(&type_failure),
            SourceFailureClass::Operational
        );
    }

    #[test]
    fn real_rejected_alternatives_retain_both_typed_sources() {
        let account = crate::test_support::ScratchLedger::default();
        let mut error = Element::construct_direct(
            &precision_wire_model::ModelOperation::raw(&SourceContext::charged(&account)),
            SourceNode::Null,
        )
        .unwrap_err();
        assert!(matches!(
            error.visit_diagnostics(&mut |_| panic!("raw alternatives have no managed custody")),
            Ok(ControlFlow::Continue(()))
        ));
        let ElementSourceError::Neither {
            address,
            element_type,
            ..
        } = error
        else {
            panic!("both alternatives must be retained")
        };
        assert!(matches!(
            std::error::Error::source(&address)
                .unwrap()
                .downcast_ref::<ObjectModelError<AddressElementSourceError>>(),
            Some(ObjectModelError::Shape(_))
        ));
        assert!(matches!(
            std::error::Error::source(&element_type)
                .unwrap()
                .downcast_ref::<ElementTypeSourceError>(),
            Some(ElementTypeSourceError::Shape(_))
        ));
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn selected_failure_is_inspected_while_earlier_unrelated_stop_skips_inspection() {
        use precision_wire_model::{ScratchRefusal, SourceFailureClass};

        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let retained = std::cell::RefCell::new(None);
            capture.retain_failure(
                &retained,
                || {
                    let failure = fixture_neither(
                        ObjectModelError::Scratch(ScratchRefusal),
                        ElementTypeSourceError::Missing,
                    );
                    assert_eq!(
                        Element::classify_source_failure(&failure),
                        SourceFailureClass::Operational
                    );
                    std::io::Error::other("selected failure")
                },
                |_| std::io::Error::other("protocol"),
            );
            Err::<(), _>(retained.into_inner().unwrap())
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.to_string() == "selected failure")
        );

        let outcome = precision_wire_model::with_typed_failure_scope(|earlier| {
            assert_eq!(earlier.capture(), Ok(true));
            let nested = precision_wire_model::with_typed_failure_scope(|capture| {
                let retained = std::cell::RefCell::<Option<std::io::Error>>::new(None);
                capture.retain_failure(
                    &retained,
                    || panic!("earlier stop prevents inspection"),
                    |_| panic!("no protocol fault"),
                );
                assert!(retained.into_inner().is_none());
                Ok::<_, std::io::Error>(())
            });
            assert!(nested.is_ok());
            Err::<(), _>(std::io::Error::other("earlier failure"))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.to_string() == "earlier failure")
        );
    }

    #[test]
    fn prior_typed_stop_precedes_untagged_form_selection() {
        let context = SourceContext::refusing();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                Element::construct_direct(
                    &precision_wire_model::ModelOperation::raw(&context),
                    SourceNode::Null
                ),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
