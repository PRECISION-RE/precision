use std::ops::ControlFlow;
use std::{cell::RefCell, error::Error};

#[cfg(test)]
use crate::ScratchRefusal;
use crate::traversal::typed_failure_scope::TypedFailureScope;
use crate::{ModelProjectionError, Projection, ScratchGrant, SourceContext};

/// Original model failure and route result retained through provider return.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct EntranceFrame<'account, Domain: Error + 'static> {
    #[builder(default)]
    failure: RefCell<Option<ModelProjectionError<Domain>>>,
    #[builder(name = state_grant)]
    _state_grant: ScratchGrant<'account>,
    #[builder(name = result_grant)]
    _result_grant: ScratchGrant<'account>,
    #[builder(default = RefCell::new(TypedFailureScope::new()))]
    typed_failure: RefCell<TypedFailureScope>,
}

impl<'account, Domain: Error + 'static> EntranceFrame<'account, Domain> {
    pub(super) fn new(
        context: &SourceContext<'account>,
    ) -> Result<ControlFlow<(), Self>, ModelProjectionError<Domain>> {
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let state_bytes = u64::try_from(size_of::<Self>()).map_err(|_| {
            crate::traversal::root_scope::record_located(
                crate::ProjectionError::WorkspaceSizeOverflow,
            )
        })?;
        let state_grant = context
            .reserve(1, state_bytes)
            .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let state_grant = state_grant?;
        let result_bytes = u64::try_from(
            size_of::<Result<Projection, ModelProjectionError<Domain>>>(),
        )
        .map_err(|_| {
            crate::traversal::root_scope::record_located(
                crate::ProjectionError::WorkspaceSizeOverflow,
            )
        })?;
        let result_grant = context
            .reserve(1, result_bytes)
            .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let result_grant = result_grant?;
        Ok(ControlFlow::Continue(
            Self::builder()
                .state_grant(state_grant)
                .result_grant(result_grant)
                .build(),
        ))
    }

    pub(super) fn refuse(&self, error: ModelProjectionError<Domain>) -> ControlFlow<()> {
        let captured = self.typed_failure.borrow_mut().capture_located();
        let selected = match captured {
            Ok(true) => Some(error),
            Ok(false) => None,
            Err(located) => Some(located.into()),
        };
        if let Some(selected) = selected {
            let previous = self.failure.replace(Some(selected));
            drop(previous);
        }
        ControlFlow::Break(())
    }

    pub(super) fn finish(
        mut self,
        projected: Result<Projection, ModelProjectionError<Domain>>,
    ) -> Result<Projection, ModelProjectionError<Domain>> {
        self.failure.get_mut().take().map_or(projected, Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate as wire_model;

    #[test]
    fn result_admission_refusal_precedes_state_release_stop() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, TypedFailureCapture};
        use std::cell::Cell;

        #[derive(Debug, bon::Builder)]
        #[builder(start_fn(vis = ""), builder_type(vis = ""))]
        struct RefuseSecond<'scope> {
            capture: &'scope TypedFailureCapture,
            #[builder(default)]
            attempts: Cell<usize>,
            #[builder(default)]
            release_stop: Cell<Option<Result<bool, crate::ProjectionError>>>,
        }
        impl ScratchAccount for RefuseSecond<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                let attempts = self.attempts.get();
                self.attempts.set(attempts + 1);
                if attempts == 0 {
                    Ok(crate::SourceScratchReceipt::raw())
                } else {
                    Err(ScratchRefusal)
                }
            }
            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                self.release_stop.set(Some(self.capture.capture()));
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let outcome = crate::with_typed_failure_scope(|capture| {
            let _scope = crate::traversal::root_scope::RootScope::enter();
            let account = RefuseSecond::builder().capture(capture).build();
            let context = SourceContext::charged(&account);
            let frame = EntranceFrame::<std::io::Error>::new(&context);
            assert!(matches!(
                frame,
                Err(ModelProjectionError::Scratch(ScratchRefusal))
            ));
            assert_eq!(account.attempts.get(), 2);
            assert_eq!(
                account.release_stop.get(),
                Some(Err(crate::ProjectionError::Scratch(ScratchRefusal)))
            );
            Ok::<(), std::io::Error>(())
        });
        assert!(outcome.is_ok());
    }

    #[test]
    fn route_bootstrap_refusal_precedes_frame_release_stop() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, TypedFailureCapture};
        use std::cell::Cell;

        #[derive(Debug, bon::Builder)]
        #[builder(start_fn(vis = ""), builder_type(vis = ""))]
        struct RefuseThird<'scope> {
            capture: &'scope TypedFailureCapture,
            #[builder(default)]
            attempts: Cell<usize>,
            #[builder(default)]
            release_stop: Cell<Option<Result<bool, crate::ProjectionError>>>,
        }
        impl ScratchAccount for RefuseThird<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                let attempts = self.attempts.get();
                self.attempts.set(attempts + 1);
                if attempts < 2 {
                    Ok(crate::SourceScratchReceipt::raw())
                } else {
                    Err(ScratchRefusal)
                }
            }
            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                if self.release_stop.get().is_none() {
                    self.release_stop.set(Some(self.capture.capture()));
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }
        #[derive(Debug)]
        struct Source;
        impl crate::SourceValue for Source {
            fn visit_source_root(&self, _: &mut crate::SourceVisitor<'_>) -> ControlFlow<()> {
                panic!("refused route delivered a source")
            }
        }

        let outcome = crate::with_typed_failure_scope(|capture| {
            let account = RefuseThird::builder().capture(capture).build();
            let context = SourceContext::charged(&account);
            let projected = super::super::route_model_entrance::<u8, _, _>(
                &context,
                &Source,
                None,
                forbidden_operation,
                (),
            );
            assert!(matches!(
                projected,
                Err(ModelProjectionError::Scratch(ScratchRefusal))
            ));
            assert_eq!(account.attempts.get(), 3);
            assert_eq!(account.release_stop.get(), Some(Ok(false)));
            Ok::<(), std::io::Error>(())
        });
        assert!(outcome.is_ok());
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the callback it stands for"
    )]
    fn count_operation<Model: crate::SourceModel>(
        state: &mut &std::cell::Cell<usize>,
        _: crate::source::ModelEntrance<'_, '_>,
    ) -> Result<Projection, ModelProjectionError<Model::Error>> {
        state.set(state.get() + 1);
        Ok(Projection::Completed)
    }

    fn forbidden_operation(
        _: &mut (),
        _: crate::source::ModelEntrance<'_, '_>,
    ) -> Result<Projection, ModelProjectionError<<u8 as crate::SourceModel>::Error>> {
        panic!("stopped model operation")
    }

    mod numeric_source {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/numeric_source.rs"
        ));
    }
    mod prepared_integer {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/prepared_integer.rs"
        ));
    }

    fn assert_source_protocol_admission<Model: crate::SourceModel>() {
        use crate::source::test_support::LimitedScratchAccount;
        use std::cell::Cell;

        let measured = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&measured);
        let ControlFlow::Continue(frame) = EntranceFrame::<Model::Error>::new(&context).unwrap()
        else {
            panic!("unexpected source stop");
        };
        let frame_bytes = measured.retained();
        drop(frame);
        assert_eq!(measured.retained(), 0);

        let account = LimitedScratchAccount::new(32 + frame_bytes);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let provider = Cell::new(0);
        let metadata = Cell::new(0);
        let operation = Cell::new(0);
        let source = numeric_source::Source::new(&provider, "7").observe_metadata(&metadata);
        let outcome = super::super::route_model_entrance::<Model, _, _>(
            &context,
            &source,
            None,
            count_operation::<Model>,
            &operation,
        );
        assert!(
            matches!(outcome, Err(ModelProjectionError::Scratch(ScratchRefusal))),
            "unadmitted source protocol for {}: {outcome:?}",
            std::any::type_name::<Model>(),
        );
        assert_eq!(provider.get(), 0);
        assert_eq!(metadata.get(), 0);
        assert_eq!(operation.get(), 0);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
        assert!(crate::projection_checkpoint().unwrap().is_continue());
    }

    #[test]
    fn direct_source_protocol_is_admitted_after_the_entry_frame() {
        assert_source_protocol_admission::<u8>();
    }

    #[test]
    fn staged_source_protocol_is_admitted_after_the_entry_frame() {
        assert_source_protocol_admission::<prepared_integer::PreparedInteger>();
    }

    #[test]
    fn buffered_source_protocol_is_admitted_before_metadata() {
        assert_source_protocol_admission::<crate::Buffered<u8>>();
    }

    fn assert_complete_frame<Domain: Error + 'static>() {
        let state_bytes = size_of::<EntranceFrame<'_, Domain>>() as u64;
        let result_bytes = size_of::<Result<Projection, ModelProjectionError<Domain>>>() as u64;
        let complete = 32 + state_bytes + result_bytes;
        for limit in [complete - 1, complete] {
            let account = crate::source::test_support::LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(32, 1).unwrap();
            let frame = EntranceFrame::<Domain>::new(&context);
            if limit == complete {
                let ControlFlow::Continue(frame) = frame.unwrap() else {
                    panic!("unexpected source stop");
                };
                assert_eq!(account.retained(), complete);
                assert_eq!(
                    frame.finish(Ok(Projection::Completed)).unwrap(),
                    Projection::Completed
                );
            } else {
                assert!(matches!(
                    frame,
                    Err(ModelProjectionError::Scratch(ScratchRefusal))
                ));
            }
            assert_eq!(account.retained(), 32);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn complete_frame_and_result_use_the_original_account_through_resolution() {
        assert_complete_frame::<std::convert::Infallible>();
        assert_complete_frame::<crate::ScalarSourceError>();
        assert_complete_frame::<std::io::Error>();
    }

    #[test]
    fn selected_failure_remains_active_during_entrance_grant_release() {
        use std::cell::Cell;

        #[derive(Debug)]
        struct ReleaseObserver<'capture> {
            capture: &'capture crate::TypedFailureCapture,
            releases: Cell<usize>,
            observed_stop: Cell<bool>,
        }

        impl crate::ScratchAccount for ReleaseObserver<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }

            fn release(&self, _: crate::ReleaseToken, _: u64, _: u64) {
                self.releases.set(self.releases.get() + 1);
                let later_stop = self.capture.capture();
                self.observed_stop
                    .set(self.observed_stop.get() && later_stop == Ok(false));
            }

            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let outcome = crate::with_typed_failure_scope(|capture| {
            let account = ReleaseObserver {
                capture,
                releases: Cell::new(0),
                observed_stop: Cell::new(true),
            };
            let context = SourceContext::charged(&account);
            let ControlFlow::Continue(frame) =
                EntranceFrame::<std::io::Error>::new(&context).unwrap()
            else {
                panic!("unexpected source stop");
            };
            assert!(
                frame
                    .refuse(ModelProjectionError::Domain {
                        source: std::io::Error::from(std::io::ErrorKind::UnexpectedEof),
                    })
                    .is_break()
            );
            let outcome = frame.finish(Ok(Projection::Stopped));
            assert_eq!(account.releases.get(), 2);
            assert!(account.observed_stop.get());
            match outcome {
                Err(ModelProjectionError::Domain { source }) => Err::<(), _>(source),
                other => panic!("expected original domain failure: {other:?}"),
            }
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::UnexpectedEof)
        );
        assert!(crate::projection_checkpoint().unwrap().is_continue());
    }

    #[test]
    fn entrance_frame_preserves_a_stop_during_either_admission() {
        use crate::source::test_support::StoppingScratchAccount;
        use std::cell::Cell;
        for refused in [false, true] {
            for slot in 0..2 {
                let outcome = crate::with_typed_failure_scope(|capture| {
                    let account = StoppingScratchAccount::new(capture, refused);
                    let context = SourceContext::charged(&account);
                    let sibling = context.reserve(1, 1).unwrap();
                    let provider = Cell::new(0);
                    let metadata = Cell::new(0);
                    let source =
                        numeric_source::Source::new(&provider, "7").observe_metadata(&metadata);
                    account.arm_after(slot);
                    assert!(matches!(
                        super::super::route_model_entrance::<u8, _, _>(
                            &context,
                            &source,
                            None,
                            forbidden_operation,
                            ()
                        ),
                        Ok(Projection::Stopped)
                    ));
                    assert_eq!(provider.get(), 0);
                    assert_eq!(metadata.get(), 0);
                    assert_eq!(account.retained(), 1);
                    drop(sibling);
                    assert_eq!(account.retained(), 0);
                    Err::<(), _>(std::io::Error::other("original entrance stop"))
                });
                assert!(
                    matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(error)) if error.to_string() == "original entrance stop")
                );
            }
        }
    }
}
