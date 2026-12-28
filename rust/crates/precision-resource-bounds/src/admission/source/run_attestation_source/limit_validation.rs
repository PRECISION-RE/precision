use std::ops::ControlFlow;

use precision_wire_model::{
    ModelProjectionError, Projection, ProjectionError, ScratchGrant, ScratchRefusal, SourceContext,
    SourceNode, TypedFailureBoundaryError, TypedFailureCapture, WireValue,
};

use crate::{ResourceBound, ResourceLimit, RunAttestationMemberError};

type ValidationState<'call, 'account, 'source> = (
    &'call SourceContext<'account>,
    ResourceBound,
    SourceNode<'source>,
    ScratchGrant<'account>,
);

pub(super) fn validate(
    context: &SourceContext<'_>,
    bound: ResourceBound,
    node: SourceNode<'_>,
) -> Result<Projection, RunAttestationMemberError> {
    if precision_wire_model::projection_checkpoint()
        .map_err(RunAttestationMemberError::Projection)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    // TODO: Separate caller setup-attempt custody from the retained result frame.
    // TODO: Complete returned-error transfer and caller destruction ownership.
    let bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<ValidationState<'_, '_, '_>>(),
                size_of::<ValidationState<'_, '_, '_>>(),
                size_of::<
                    fn(
                        &TypedFailureCapture,
                        ValidationState<'_, '_, '_>,
                    ) -> Result<Projection, RunAttestationMemberError>,
                >(),
                size_of::<&TypedFailureCapture>(),
                size_of::<&SourceContext<'_>>(),
                size_of::<ResourceBound>(),
                size_of::<SourceNode<'_>>(),
                size_of::<TypedFailureCapture>(),
                size_of::<Result<Projection, RunAttestationMemberError>>(),
                size_of::<Result<Projection, RunAttestationMemberError>>(),
                size_of::<Result<Projection, TypedFailureBoundaryError<RunAttestationMemberError>>>(
                ),
                size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
                size_of::<ScratchGrant<'_>>(),
                size_of::<Result<u64, ProjectionError>>(),
                size_of::<
                    Result<
                        Projection,
                        ModelProjectionError<precision_decimal_integer::DecimalSourceError>,
                    >,
                >(),
                size_of::<ModelProjectionError<precision_decimal_integer::DecimalSourceError>>(),
                size_of::<RunAttestationMemberError>(),
                size_of::<fn(&dyn WireValue) -> ControlFlow<()>>(),
                size_of::<&mut dyn FnMut(&dyn WireValue) -> ControlFlow<()>>(),
                size_of::<u64>(),
            ],
        )
    }
    .map_err(RunAttestationMemberError::Projection)?;
    let frame = context.reserve(1, bytes);
    if precision_wire_model::projection_checkpoint()
        .map_err(RunAttestationMemberError::Projection)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let frame = frame.map_err(|source| RunAttestationMemberError::Limit {
        bound,
        source: ModelProjectionError::Scratch(source),
    })?;
    precision_wire_model::with_typed_failure_state((context, bound, node, frame), validate_scoped)
        .map_err(|error| match error {
            TypedFailureBoundaryError::Operation(source) => source,
            TypedFailureBoundaryError::Unreported => {
                RunAttestationMemberError::Projection(ProjectionError::UnreportedTypedFailure)
            }
        })
}

fn validate_scoped(
    capture: &TypedFailureCapture,
    (context, bound, node, frame): ValidationState<'_, '_, '_>,
) -> Result<Projection, RunAttestationMemberError> {
    let outcome = validate_prepared(capture, context, bound, node);
    drop(frame);
    if outcome.is_ok()
        && precision_wire_model::projection_checkpoint()
            .map_err(RunAttestationMemberError::Projection)?
            .is_break()
    {
        return Ok(Projection::Stopped);
    }
    outcome
}

fn validate_prepared(
    capture: &TypedFailureCapture,
    context: &SourceContext<'_>,
    bound: ResourceBound,
    node: SourceNode<'_>,
) -> Result<Projection, RunAttestationMemberError> {
    let setup_bytes = match const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<
                    Result<
                        ControlFlow<(), u64>,
                        ModelProjectionError<precision_decimal_integer::DecimalSourceError>,
                    >,
                >(),
                size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
                size_of::<ScratchGrant<'_>>(),
                size_of::<u64>(),
            ],
        )
    } {
        Ok(bytes) => bytes,
        Err(source) => return select(capture, bound, source.into()),
    };
    let setup = match context.reserve(1, setup_bytes) {
        Ok(setup) => setup,
        Err(source) => return select(capture, bound, ModelProjectionError::Scratch(source)),
    };
    match precision_wire_model::model_projection_checkpoint::<
        precision_decimal_integer::DecimalSourceError,
    >() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => return select(capture, bound, source),
    }
    let bytes = match precision_wire_model::model_source_factory_bytes::<ResourceLimit>() {
        Ok(ControlFlow::Continue(bytes)) => bytes,
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => return select(capture, bound, source),
    };
    let factory = match context.reserve(1, bytes) {
        Ok(factory) => factory,
        Err(source) => return select(capture, bound, ModelProjectionError::Scratch(source)),
    };
    let bootstrap = match precision_wire_model::prepare_model_source::<ResourceLimit>(context) {
        Ok(ControlFlow::Continue(bootstrap)) => bootstrap,
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => {
            let outcome = select(capture, bound, source);
            drop(factory);
            return outcome;
        }
    };
    drop(factory);
    match precision_wire_model::model_projection_checkpoint::<
        precision_decimal_integer::DecimalSourceError,
    >() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => return select(capture, bound, source),
    }
    drop(setup);
    match precision_wire_model::model_projection_checkpoint::<
        precision_decimal_integer::DecimalSourceError,
    >() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => return select(capture, bound, source),
    }
    let mut visitor: fn(&dyn WireValue) -> ControlFlow<()> = ignore;
    let outcome =
        precision_wire_model::project_model_source::<ResourceLimit>(bootstrap, node, &mut visitor);
    match outcome {
        Ok(projection) => Ok(projection),
        Err(source) => select(capture, bound, source),
    }
}

fn ignore(_: &dyn WireValue) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn select(
    capture: &TypedFailureCapture,
    bound: ResourceBound,
    source: ModelProjectionError<precision_decimal_integer::DecimalSourceError>,
) -> Result<Projection, RunAttestationMemberError> {
    match precision_wire_model::model_projection_checkpoint::<
        precision_decimal_integer::DecimalSourceError,
    >() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => return Err(RunAttestationMemberError::Limit { bound, source }),
    }
    match capture.capture() {
        Ok(true) => Err(RunAttestationMemberError::Limit { bound, source }),
        Ok(false) => Ok(Projection::Stopped),
        Err(source) => Err(RunAttestationMemberError::Projection(source)),
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, ops::ControlFlow};

    use precision_wire_model::{
        ModelProjectionError, Projection, ReleaseToken, ScratchAccount, ScratchRefusal,
        SourceContext, SourceNode, SourceScratchReceipt, WireText,
    };

    use crate::{ResourceBound, RunAttestationMemberError};

    #[derive(Debug, bon::Builder)]
    struct Account {
        #[builder(default)]
        retained: Cell<u64>,
        #[builder(default)]
        attempts: Cell<usize>,
        #[builder(default)]
        refuse_on: Cell<Option<usize>>,
    }

    impl ScratchAccount for Account {
        fn reserve(&self, count: u64, size: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            self.attempts.set(self.attempts.get() + 1);
            if self.refuse_on.get() == Some(self.attempts.get()) {
                return Err(ScratchRefusal);
            }
            let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
            self.retained.set(
                self.retained
                    .get()
                    .checked_add(bytes)
                    .ok_or(ScratchRefusal)?,
            );
            Ok(SourceScratchReceipt::raw())
        }

        fn release(&self, _: ReleaseToken, count: u64, size: u64) {
            self.retained.set(
                self.retained
                    .get()
                    .checked_sub(count.checked_mul(size).unwrap())
                    .unwrap(),
            );
        }

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }

    #[test]
    fn validation_preserves_sibling_and_releases_all_working_grants() {
        let account = Account::builder().build();
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let result = super::validate(
            &context,
            ResourceBound::PassMemory,
            SourceNode::Text(WireText::Utf8("7")),
        );
        assert!(matches!(result, Ok(Projection::Completed)));
        assert_eq!(account.retained.get(), 1);
        drop(sibling);
        assert_eq!(account.retained.get(), 0);
    }

    #[test]
    fn refusal_preserves_the_original_limit_owner() {
        let result = super::validate(
            &SourceContext::refusing(),
            ResourceBound::PassMemory,
            SourceNode::Text(WireText::Utf8("7")),
        );
        assert!(matches!(
            result,
            Err(RunAttestationMemberError::Limit {
                bound: ResourceBound::PassMemory,
                source: ModelProjectionError::Scratch(_),
            })
        ));
    }

    #[test]
    fn invalid_limit_retains_its_domain_cause_and_releases_working_grants() {
        let account = Account::builder().build();
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let result = super::validate(
            &context,
            ResourceBound::PassMemory,
            SourceNode::Text(WireText::Utf8("invalid")),
        );
        assert!(matches!(
            result,
            Err(RunAttestationMemberError::Limit {
                bound: ResourceBound::PassMemory,
                source: ModelProjectionError::Domain { .. },
            })
        ));
        assert_eq!(account.retained.get(), 1);
        drop(sibling);
        assert_eq!(account.retained.get(), 0);
    }

    #[test]
    fn invalid_limit_precedes_a_later_release_stop() {
        use precision_wire_model::{CharacterVisitor, TypedFailureCapture, WireCharacters};

        #[derive(Debug, bon::Builder)]
        struct StoppingAccount<'a> {
            capture: &'a TypedFailureCapture,
            armed: &'a Cell<bool>,
            attempted: &'a Cell<bool>,
            #[builder(default)]
            retained: Cell<u64>,
        }
        impl ScratchAccount for StoppingAccount<'_> {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<SourceScratchReceipt, ScratchRefusal> {
                let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
                self.retained.set(
                    self.retained
                        .get()
                        .checked_add(bytes)
                        .ok_or(ScratchRefusal)?,
                );
                Ok(SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, count: u64, size: u64) {
                self.retained.set(
                    self.retained
                        .get()
                        .checked_sub(count.checked_mul(size).unwrap())
                        .unwrap(),
                );
                if self.armed.replace(false) {
                    self.attempted.set(true);
                    assert_eq!(self.capture.capture(), Ok(false));
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        #[derive(Debug)]
        struct InvalidCharacters<'a>(&'a Cell<bool>);
        impl WireCharacters for InvalidCharacters<'_> {
            fn utf8_len(&self) -> usize {
                1
            }

            fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
                let outcome = visitor('x');
                self.0.set(true);
                outcome
            }
        }

        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let armed = Cell::new(false);
            let attempted = Cell::new(false);
            let account = StoppingAccount::builder()
                .capture(capture)
                .armed(&armed)
                .attempted(&attempted)
                .build();
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let text = InvalidCharacters(&armed);
            let result = super::validate(
                &context,
                ResourceBound::PassMemory,
                SourceNode::Text(WireText::Characters(&text)),
            );
            assert!(matches!(
                result,
                Err(RunAttestationMemberError::Limit {
                    bound: ResourceBound::PassMemory,
                    source: ModelProjectionError::Domain { .. },
                })
            ));
            assert!(attempted.get(), "the later release must attempt its stop");
            assert_eq!(account.retained.get(), 1);
            drop(sibling);
            assert_eq!(account.retained.get(), 0);
            Ok::<_, std::io::Error>(())
        });
        assert!(outcome.is_ok());
    }

    #[test]
    fn setup_refusal_preserves_sibling_and_allows_reuse() {
        let account = Account::builder().build();
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        account.refuse_on.set(Some(3));
        let result = super::validate(
            &context,
            ResourceBound::PassMemory,
            SourceNode::Text(WireText::Utf8("7")),
        );
        assert!(matches!(
            result,
            Err(RunAttestationMemberError::Limit {
                bound: ResourceBound::PassMemory,
                source: ModelProjectionError::Scratch(_),
            })
        ));
        assert_eq!(account.attempts.get(), 3);
        assert_eq!(account.retained.get(), 1);
        account.refuse_on.set(None);
        let result = super::validate(
            &context,
            ResourceBound::PassMemory,
            SourceNode::Text(WireText::Utf8("7")),
        );
        assert!(matches!(result, Ok(Projection::Completed)));
        assert_eq!(account.retained.get(), 1);
        drop(sibling);
        assert_eq!(account.retained.get(), 0);
    }

    #[test]
    fn earlier_typed_stop_prevents_validation_admission() {
        let account = Account::builder().build();
        let context = SourceContext::charged(&account);
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let result = super::validate(
                &context,
                ResourceBound::PassMemory,
                SourceNode::Text(WireText::Utf8("7")),
            );
            assert!(matches!(result, Ok(Projection::Stopped)));
            assert_eq!(account.retained.get(), 0);
            assert_eq!(account.attempts.get(), 0);
            Err::<ControlFlow<()>, _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted
        ));
    }
}
