use std::{marker::PhantomData, ops::ControlFlow};

use crate::traversal::root_scope::{Located, RootFault, record_fault};
use crate::{
    Projection, ProjectionError, ScopedSourceScratchReceipt, ScratchRefusal, SourceContext,
};

/// Owns the exact projection result until its caller maps the verdict.
#[derive(Debug)]
pub(crate) struct ProjectionReturnAdmission<'context, 'account, Error> {
    context: Option<&'context SourceContext<'account>>,
    receipt: Option<ScopedSourceScratchReceipt<'account>>,
    result: PhantomData<fn() -> Error>,
}

impl<'context, 'account, Error> ProjectionReturnAdmission<'context, 'account, Error> {
    pub(super) fn context(&self) -> Option<&'context SourceContext<'account>> {
        self.context
    }

    pub(super) fn vacant_reply_bytes(&self) -> usize {
        if self.receipt.is_some() {
            size_of::<Result<Result<Projection, Error>, ProjectionError>>()
        } else {
            0
        }
    }

    pub(super) fn into_receipt(self) -> Option<ScopedSourceScratchReceipt<'account>> {
        self.receipt
    }
}

pub(crate) fn admit_bound_projection_return<'context, 'account, Error>(
    context: Option<&'context SourceContext<'account>>,
    pending_reply: usize,
) -> Result<ControlFlow<(), ProjectionReturnAdmission<'context, 'account, Error>>, ProjectionError>
{
    type Verdict<E> = Result<Result<Projection, E>, ProjectionError>;
    type Grant<'a> = Option<ScopedSourceScratchReceipt<'a>>;
    // Include the padding of the delivered verdict and receipt.
    let transport = size_of::<(Verdict<Error>, Grant<'_>)>();
    let reply = transport - size_of::<Grant<'_>>();
    let binding = size_of::<Option<&SourceContext<'_>>>();
    let retained = reply
        .checked_add(binding)
        .ok_or_else(|| record_fault(ProjectionError::WorkspaceSizeOverflow))?;
    admit_return_bytes(context, retained, pending_reply).map(|flow| {
        flow.map_continue(|receipt| ProjectionReturnAdmission {
            context,
            receipt,
            result: PhantomData,
        })
    })
}

/// Retains the caller's concrete located protocol return under the original account.
pub(crate) fn admit_located_return<'account, Error>(
    context: Option<&SourceContext<'account>>,
) -> Result<ControlFlow<(), Option<ScopedSourceScratchReceipt<'account>>>, Located> {
    admit_return_bytes(
        context,
        size_of::<Result<Result<Projection, Error>, Located>>(),
        0,
    )
}

/// Retains the caller's concrete unlocated protocol return under the original account.
pub(crate) fn admit_return<'account, Error>(
    context: Option<&SourceContext<'account>>,
) -> Result<ControlFlow<(), Option<ScopedSourceScratchReceipt<'account>>>, Located> {
    admit_return_bytes(
        context,
        size_of::<Result<Result<Projection, Error>, ProjectionError>>(),
        0,
    )
}

/// Keeps the caller's original admission while its final result slot is still empty.
pub(crate) fn admit_mapped_return<'account>(
    context: Option<&SourceContext<'account>>,
    pending_reply: usize,
) -> Result<ControlFlow<(), Option<ScopedSourceScratchReceipt<'account>>>, ProjectionError> {
    admit_return_bytes(context, 0, pending_reply)
}

fn admit_return_bytes<'account, Fault: RootFault>(
    context: Option<&SourceContext<'account>>,
    return_bytes: usize,
    pending_reply: usize,
) -> Result<ControlFlow<(), Option<ScopedSourceScratchReceipt<'account>>>, Fault> {
    type Grant<'account> = Option<ScopedSourceScratchReceipt<'account>>;
    if Fault::checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let receiving = size_of::<(
        Result<Grant<'_>, ScratchRefusal>,
        Result<ControlFlow<()>, Fault>,
    )>()
    .max(size_of::<
        Option<Result<ScopedSourceScratchReceipt<'_>, ScratchRefusal>>,
    >());
    let transferring = size_of::<Result<ControlFlow<(), Grant<'_>>, Fault>>();
    // The raw receipt and its checkpoint have retired before the protocol
    // constructs a return. Only its live grant overlaps that return.
    let retained = crate::checked_workspace_size(0, &[return_bytes, size_of::<Grant<'_>>()])
        .map_err(Fault::record)?;
    let bytes = retained.max(receiving.max(transferring).saturating_sub(pending_reply) as u64);
    let reservation = context
        .map(|context| context.reserve_scoped(1, bytes))
        .transpose();
    if Fault::checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    reservation
        .map(ControlFlow::Continue)
        .map_err(|source| Fault::record(source.into()))
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;
    use crate::source::test_support::LimitedScratchAccount;

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn unrepresentable_return_workspace_does_not_reach_the_account() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let result = admit_return_bytes(Some(&context), usize::MAX, 0);
        assert!(matches!(
            result,
            Err(Located {
                cause: ProjectionError::WorkspaceSizeOverflow,
                ..
            })
        ));
        assert_eq!(account.retained(), 1);
        assert_eq!(account.refusal(), None);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn both_protocol_return_carriers_preserve_the_original_sibling() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let ControlFlow::Continue(located) =
            admit_located_return::<Infallible>(Some(&context)).unwrap()
        else {
            panic!("unexpected located stop");
        };
        let located_retained = account.retained();
        assert!(located_retained > 1);
        let ControlFlow::Continue(unlocated) = admit_return::<Infallible>(Some(&context)).unwrap()
        else {
            panic!("unexpected unlocated stop");
        };
        assert!(account.retained() > located_retained);
        drop(unlocated);
        assert_eq!(account.retained(), located_retained);
        drop(located);
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn typed_stop_during_return_admission_wins_over_refusal() {
        for refused in [false, true] {
            let outcome = crate::with_typed_failure_scope(|capture| {
                let account =
                    crate::source::test_support::StoppingScratchAccount::new(capture, refused);
                let context = SourceContext::charged(&account);
                let sibling = context.reserve(1, 1).unwrap();
                account.arm();
                assert!(matches!(
                    admit_located_return::<Infallible>(Some(&context)),
                    Ok(ControlFlow::Break(()))
                ));
                assert_eq!(account.retained(), 1);
                drop(sibling);
                assert_eq!(account.retained(), 0);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(error)) if error.kind() == std::io::ErrorKind::Interrupted)
            );
        }
    }
}
