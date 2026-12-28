use crate::{
    BufferedConsumption, BufferedSourceConstruction, BufferedSourceError, ProjectionError,
    ScratchGrant, SourceContext, SourceValue, SourceVisitor,
};
use std::ops::ControlFlow;

/// Borrowed source whose buffered entrance performs a fresh complete owned acquisition.
#[derive(Debug)]
pub struct OwnedSource<'source, 'account> {
    source: &'source dyn SourceValue,
    context: SourceContext<'account>,
    _residency: ScratchGrant<'account>,
}
impl<'source, 'account> OwnedSource<'source, 'account> {
    fn workspace_bytes() -> Result<u64, ProjectionError> {
        type Receipt<'account> = Result<ScratchGrant<'account>, crate::ScratchRefusal>;
        let admission = crate::checked_workspace_size(
            0,
            &[
                size_of::<Receipt<'_>>(),
                size_of::<Result<ControlFlow<()>, ProjectionError>>(),
            ],
        )?;
        // The receipt moves into the carrier, which moves into the reply.
        // Only the receipt and its pending-checkpoint reply can coexist.
        let transfer =
            size_of::<Self>().max(size_of::<Result<ControlFlow<(), Self>, ProjectionError>>());
        let transfer = crate::checked_workspace_size(0, &[transfer])?;
        Ok(admission.max(transfer))
    }

    /// Admits a borrowed provider and its owned-acquisition carrier.
    ///
    /// # Errors
    /// Original account or pending projection refusal.
    pub fn new(
        context: &SourceContext<'account>,
        source: &'source dyn SourceValue,
    ) -> Result<ControlFlow<(), Self>, ProjectionError> {
        if crate::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let bytes = Self::workspace_bytes().map_err(crate::traversal::root_scope::record_fault)?;
        let residency = context.reserve(1, bytes);
        if crate::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(Self {
            source,
            context: *context,
            _residency: residency?,
        }))
    }

    /// Completes acquisition before later declaration processing.
    /// The governed caller owns the returned outcome through classification and transfer.
    #[must_use]
    pub fn check_acquisition(&self) -> super::OwnedAcquisitionResult<'_> {
        let outcome = match self.context.local_source_checkpoint() {
            Ok(Some(ControlFlow::Continue(()))) => {
                super::owned_acquisition_check::check_owned_source_locally(
                    &self.context,
                    self.source,
                    BufferedSourceError::from,
                    std::convert::identity,
                )
            }
            Ok(Some(ControlFlow::Break(()))) => Ok(crate::Projection::Stopped),
            Ok(None) => {
                super::owned_acquisition_check::check_owned_source(&self.context, self.source)
            }
            Err(source) => Err(source.into()),
        };
        super::OwnedAcquisitionResult::new(outcome)
    }

    /// Checks acquisition when the caller needs only the verdict and owns its reply.
    ///
    /// The outer error is preparation refusal. The inner error is the original
    /// acquired source result.
    ///
    /// # Errors
    /// Original projection, admission or acquisition refusal.
    #[doc(hidden)]
    pub fn check_acquisition_in(
        context: &SourceContext<'account>,
        source: &'source dyn SourceValue,
    ) -> Result<Result<crate::Projection, BufferedSourceError>, ProjectionError> {
        if context.can_share_local_acquisition() {
            if crate::projection_checkpoint()?.is_break() {
                return Ok(Ok(crate::Projection::Stopped));
            }
            match context.local_source_checkpoint() {
                Ok(Some(ControlFlow::Continue(()))) => {
                    return Ok(super::owned_acquisition_check::check_owned_source_locally(
                        context,
                        source,
                        BufferedSourceError::from,
                        std::convert::identity,
                    ));
                }
                Ok(Some(ControlFlow::Break(()))) => return Ok(Ok(crate::Projection::Stopped)),
                Err(source) => return Ok(Err(source.into())),
                Ok(None) => {}
            }
        }
        let ControlFlow::Continue(owned) = Self::new(context, source)? else {
            return Ok(Ok(crate::Projection::Stopped));
        };
        Ok(*owned.check_acquisition().outcome())
    }

    /// Constructs a model from a fresh acquisition with owned consumption.
    /// The model entrance validates and normalizes the producer's root once.
    /// The caller admits the returned value or failure through its final transfer.
    ///
    /// # Errors
    /// Original workspace, acquisition, source protocol or model refusal.
    pub fn construct_model<T: BufferedSourceConstruction>(
        &self,
    ) -> crate::source::construct_model_value::BufferedConstruction<T> {
        crate::source::construct_model_value::construct_owned_model_value::<T>(
            &self.context,
            self.source,
        )
    }
}
impl SourceValue for OwnedSource<'_, '_> {
    fn buffered_consumption(&self) -> BufferedConsumption {
        BufferedConsumption::Owned
    }
    fn visit_buffered_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        super::owned_acquisition_delivery::deliver_owned_source(&self.context, self.source, visitor)
            .map(ControlFlow::from)
    }
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        self.source.visit_source_root(visitor)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::ModelProjectionError;
    use crate::Projection;
    use crate::source::test_support::{LimitedScratchAccount, StoppingScratchAccount};

    #[derive(Debug, Default)]
    struct Source(Cell<usize>);

    impl SourceValue for Source {
        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            self.0.set(self.0.get() + 1);
            visitor(crate::SourceNode::Null)
        }
        fn visit_buffered_source_root(
            &self,
            _: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            self.0.set(self.0.get() + 1);
            Err(BufferedSourceError::Acquisition(
                crate::BufferedAcquisitionError::UnavailableRoot,
            ))
        }
    }

    #[test]
    fn original_account_admits_the_owned_source_before_provider_effects() {
        let bytes = OwnedSource::workspace_bytes().unwrap();
        for limit in [32 + bytes - 1, 32 + bytes] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let source = Source::default();
            let owned = OwnedSource::new(&context, &source);
            if limit == 32 + bytes {
                let ControlFlow::Continue(owned) = owned.unwrap() else {
                    panic!("unexpected stop")
                };
                assert_eq!(account.retained(), limit);
                assert_eq!(source.0.get(), 0);
                drop(owned);
            } else {
                assert!(matches!(
                    owned,
                    Err(ProjectionError::Scratch(crate::ScratchRefusal))
                ));
                assert_eq!(source.0.get(), 0);
            }
            assert_eq!(account.retained(), 32);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn typed_stop_during_owned_source_admission_precedes_refusal() {
        for refused in [false, true] {
            let outcome = crate::with_typed_failure_scope(|capture| {
                let account = StoppingScratchAccount::new(capture, refused);
                let context = SourceContext::charged(&account);
                let sibling = context.reserve(1, 1).unwrap();
                let source = Source::default();
                account.arm();
                assert!(matches!(
                    OwnedSource::new(&context, &source),
                    Ok(ControlFlow::Break(()))
                ));
                assert_eq!(source.0.get(), 0);
                assert_eq!(account.retained(), 1);
                drop(sibling);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
            );
        }
    }

    #[test]
    fn completed_acquisition_failure_remains_owned_until_classified() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let source = Source::default();
        let ControlFlow::Continue(owned) = OwnedSource::new(&context, &source).unwrap() else {
            panic!("unexpected stop")
        };
        let retained = account.retained();
        let result = owned.check_acquisition();
        assert!(matches!(
            result.outcome(),
            Err(BufferedSourceError::Acquisition(
                crate::BufferedAcquisitionError::UnavailableRoot
            ))
        ));
        assert_eq!(source.0.get(), 1);
        assert_eq!(account.retained(), retained);
        drop(owned);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn invocation_refusal_precedes_the_buffered_provider() {
        let wrapper_bytes = OwnedSource::workspace_bytes().unwrap();
        let invocation_bytes = super::super::owned_acquisition_check::owned_check_bytes().unwrap();
        let account = LimitedScratchAccount::new(32 + wrapper_bytes + invocation_bytes - 1);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let source = Source::default();
        let ControlFlow::Continue(owned) = OwnedSource::new(&context, &source).unwrap() else {
            panic!("unexpected stop")
        };
        let retained = account.retained();
        let result = owned.check_acquisition();
        assert!(matches!(
            result.outcome(),
            Err(BufferedSourceError::Scratch(crate::ScratchRefusal))
        ));
        assert_eq!(source.0.get(), 0);
        assert_eq!(account.retained(), retained);
        drop(owned);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn invocation_admission_stop_precedes_refusal_and_provider() {
        for refused in [false, true] {
            let outcome = crate::with_typed_failure_scope(|capture| {
                let account = StoppingScratchAccount::new(capture, refused);
                let context = SourceContext::charged(&account);
                let sibling = context.reserve(1, 1).unwrap();
                let source = Source::default();
                let ControlFlow::Continue(owned) = OwnedSource::new(&context, &source).unwrap()
                else {
                    panic!("unexpected stop")
                };
                let retained = account.retained();
                account.arm();
                let result = owned.check_acquisition();
                assert!(matches!(result.outcome(), Ok(Projection::Stopped)));
                assert_eq!(source.0.get(), 0);
                assert_eq!(account.retained(), retained);
                drop(owned);
                assert_eq!(account.retained(), 1);
                drop(sibling);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
            );
        }
    }

    #[test]
    fn acquisition_failure_precedes_a_later_release_stop() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, TypedFailureCapture};

        #[derive(Debug)]
        struct ReleaseStop<'a> {
            capture: &'a TypedFailureCapture,
            armed: &'a Cell<bool>,
            attempted: &'a Cell<Option<Result<bool, ProjectionError>>>,
            local: bool,
        }
        impl ScratchAccount for ReleaseStop<'_> {
            fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
                self.local.then_some(ControlFlow::Continue(()))
            }

            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                if self.armed.replace(false) {
                    self.attempted.set(Some(self.capture.capture()));
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }
        #[derive(Debug)]
        struct FailingSource<'a>(&'a Cell<bool>);
        impl SourceValue for FailingSource<'_> {
            fn buffered_consumption(&self) -> BufferedConsumption {
                panic!("owned acquisition uses the explicitly selected consumption mode")
            }

            fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
                panic!()
            }
            fn visit_buffered_source_root(
                &self,
                _: &mut SourceVisitor<'_>,
            ) -> Result<ControlFlow<()>, BufferedSourceError> {
                self.0.set(true);
                Err(BufferedSourceError::Acquisition(
                    crate::BufferedAcquisitionError::UnavailableRoot,
                ))
            }
        }
        enum Entrance {
            Check,
            Replay,
            Construct,
        }
        let missing =
            BufferedSourceError::Acquisition(crate::BufferedAcquisitionError::UnavailableRoot);
        for (entrance, local) in [
            (Entrance::Check, false),
            (Entrance::Replay, false),
            (Entrance::Construct, false),
            (Entrance::Construct, true),
        ] {
            let armed = Cell::new(false);
            let attempted = Cell::new(None);
            let outcome = crate::with_typed_failure_scope(|capture| {
                let account = ReleaseStop {
                    capture,
                    armed: &armed,
                    attempted: &attempted,
                    local,
                };
                let context = SourceContext::charged(&account);
                let source = FailingSource(&armed);
                let ControlFlow::Continue(owned) = OwnedSource::new(&context, &source).unwrap()
                else {
                    panic!("unexpected stop")
                };
                let cause = match entrance {
                    Entrance::Check => owned.check_acquisition().outcome().unwrap_err(),
                    Entrance::Replay => owned
                        .visit_buffered_source_root(&mut |_| {
                            panic!("failed acquisition delivered a root")
                        })
                        .unwrap_err(),
                    Entrance::Construct => match owned.construct_model::<u8>() {
                        Err(ModelProjectionError::Acquisition { source }) => source,
                        other => panic!("expected the original acquisition failure, got {other:?}"),
                    },
                };
                assert_eq!(cause, missing);
                assert_eq!(attempted.get(), Some(Ok(false)));
                Ok::<(), std::io::Error>(())
            });
            assert!(outcome.is_ok());
        }
    }

    #[test]
    fn typed_stop_precedes_a_later_acquisition_failure() {
        #[derive(Debug)]
        struct StoppingSource<'a> {
            capture: &'a crate::TypedFailureCapture,
            attempted: &'a Cell<bool>,
        }
        impl SourceValue for StoppingSource<'_> {
            fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
                panic!()
            }
            fn visit_buffered_source_root(
                &self,
                _: &mut SourceVisitor<'_>,
            ) -> Result<ControlFlow<()>, BufferedSourceError> {
                assert_eq!(self.capture.capture(), Ok(true));
                self.attempted.set(true);
                Err(BufferedSourceError::Acquisition(
                    crate::BufferedAcquisitionError::UnavailableRoot,
                ))
            }
        }
        for replay in [false, true] {
            let attempted = Cell::new(false);
            let outcome = crate::with_typed_failure_scope(|capture| {
                let account = LimitedScratchAccount::new(u64::MAX);
                let context = SourceContext::charged(&account);
                let source = StoppingSource {
                    capture,
                    attempted: &attempted,
                };
                let ControlFlow::Continue(owned) = OwnedSource::new(&context, &source).unwrap()
                else {
                    panic!("unexpected stop")
                };
                let result = if replay {
                    owned.visit_buffered_source_root(&mut |_| {
                        panic!("stopped acquisition delivered a root")
                    })
                } else {
                    (*owned.check_acquisition().outcome()).map(ControlFlow::from)
                };
                assert!(matches!(result, Ok(ControlFlow::Break(()))));
                assert!(attempted.get());
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
            );
        }
    }

    #[test]
    fn caller_keeps_distinct_results_while_another_replay_runs() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let source = Source::default();
        let ControlFlow::Continue(owned) = OwnedSource::new(&context, &source).unwrap() else {
            panic!("unexpected stop")
        };
        let wrapper_retained = account.retained();
        let result_bytes = size_of::<super::super::OwnedAcquisitionResult<'_>>() as u64;
        let first_owner = context.reserve(1, result_bytes).unwrap();
        let first = owned.check_acquisition();
        let second_owner = context.reserve(1, result_bytes).unwrap();
        let second = owned.check_acquisition();
        assert_eq!(account.retained(), wrapper_retained + 2 * result_bytes);
        let replay =
            owned.visit_buffered_source_root(&mut |_| panic!("unavailable source delivered"));
        assert!(matches!(
            replay,
            Err(BufferedSourceError::Acquisition(
                crate::BufferedAcquisitionError::UnavailableRoot
            ))
        ));
        assert!(matches!(
            first.outcome(),
            Err(BufferedSourceError::Acquisition(
                crate::BufferedAcquisitionError::UnavailableRoot
            ))
        ));
        assert!(matches!(
            second.outcome(),
            Err(BufferedSourceError::Acquisition(
                crate::BufferedAcquisitionError::UnavailableRoot
            ))
        ));
        assert_eq!(source.0.get(), 3);
        assert_eq!(account.retained(), wrapper_retained + 2 * result_bytes);
        drop(second_owner);
        drop(first_owner);
        drop(owned);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn replay_reentry_admits_a_separate_check_with_an_earlier_result_live() {
        #[derive(Debug)]
        struct DeliveringSource;
        impl SourceValue for DeliveringSource {
            fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
                visitor(crate::SourceNode::Null)
            }
            fn visit_buffered_source_root(
                &self,
                visitor: &mut SourceVisitor<'_>,
            ) -> Result<ControlFlow<()>, BufferedSourceError> {
                Ok(visitor(crate::SourceNode::Null))
            }
        }
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let source = DeliveringSource;
        let ControlFlow::Continue(owned) = OwnedSource::new(&context, &source).unwrap() else {
            panic!("unexpected stop")
        };
        let result_bytes = size_of::<super::super::OwnedAcquisitionResult<'_>>() as u64;
        let first_owner = context.reserve(1, result_bytes).unwrap();
        let first = owned.check_acquisition();
        assert!(matches!(first.outcome(), Ok(Projection::Completed)));
        let prior = account.retained();
        let mut reached = false;
        let replay = owned.visit_buffered_source_root(&mut |_| {
            reached = true;
            assert!(account.retained() > prior);
            let nested_owner = context.reserve(1, result_bytes).unwrap();
            let nested = owned.check_acquisition();
            assert!(matches!(nested.outcome(), Ok(Projection::Completed)));
            drop(nested_owner);
            ControlFlow::Continue(())
        });
        assert!(matches!(replay, Ok(ControlFlow::Continue(()))));
        assert!(reached);
        assert_eq!(account.retained(), prior);
        drop(first_owner);
        drop(owned);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}
