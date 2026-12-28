use std::ops::ControlFlow;

use crate::{BufferedSourceError, ProjectionError, ScratchGrant, SourceContext};

/// Original normalization failure retained through provider return.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct AcquisitionFailure<'account> {
    pub(super) cause: Option<BufferedSourceError>,
    #[builder(name = residency)]
    _residency: Option<ScratchGrant<'account>>,
}

impl<'account> AcquisitionFailure<'account> {
    pub(super) fn new(
        context: Option<&SourceContext<'account>>,
    ) -> Result<ControlFlow<(), Self>, ProjectionError> {
        if crate::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let residency = match context {
            Some(context) => {
                let bytes = u64::try_from(size_of::<Self>())
                    .map_err(|_| ProjectionError::WorkspaceSizeOverflow)?;
                Some(context.reserve(1, bytes))
            }
            None => None,
        }
        .transpose();
        if crate::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let residency = residency?;
        Ok(ControlFlow::Continue(
            Self::builder().maybe_residency(residency).build(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScratchRefusal;
    use crate::source::test_support::LimitedScratchAccount;

    #[test]
    fn exact_failure_storage_preserves_siblings_and_unwind_release() {
        let bytes = size_of::<AcquisitionFailure<'_>>() as u64;
        for limit in [32 + bytes - 1, 32 + bytes] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let failure = AcquisitionFailure::new(Some(&context));
            if limit == 32 + bytes {
                let ControlFlow::Continue(mut failure) = failure.unwrap() else {
                    panic!("unexpected stop")
                };
                assert_eq!(account.retained(), limit);
                failure.cause = Some(BufferedSourceError::Scratch(ScratchRefusal));
                let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                    assert_eq!(
                        failure.cause,
                        Some(BufferedSourceError::Scratch(ScratchRefusal))
                    );
                    let _retained_failure = failure;
                    panic!("acquisition failure unwind");
                }));
                assert!(panic.is_err());
            } else {
                assert!(matches!(
                    failure,
                    Err(ProjectionError::Scratch(ScratchRefusal))
                ));
            }
            assert_eq!(account.retained(), 32);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
        let ControlFlow::Continue(failure) = AcquisitionFailure::new(None).unwrap() else {
            panic!("unexpected stop")
        };
        assert!(failure.cause.is_none());
    }

    #[test]
    fn typed_stop_during_failure_admission_precedes_refusal() {
        for refused in [false, true] {
            let outcome = crate::with_typed_failure_scope(|capture| {
                let account =
                    crate::source::test_support::StoppingScratchAccount::new(capture, refused);
                let context = SourceContext::charged(&account);
                let sibling = context.reserve(1, 1).unwrap();
                account.arm();
                assert!(matches!(
                    AcquisitionFailure::new(Some(&context)),
                    Ok(ControlFlow::Break(()))
                ));
                assert_eq!(account.retained(), 1);
                drop(sibling);
                assert_eq!(account.retained(), 0);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
            );
        }
    }
}
