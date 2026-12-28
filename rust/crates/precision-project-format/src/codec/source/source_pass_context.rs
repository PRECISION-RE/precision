use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{ScratchAccount, SourceContext};
use std::ops::ControlFlow;

use crate::codec::SourceError;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};

/// Original source context and its simultaneous residency.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(in crate::codec) struct SourcePassContext<
    'pass,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    pub(in crate::codec) context: SourceContext<'pass>,
    #[builder(name = residency)]
    _residency: MemoryReservation<'workspace, 'resources, A>,
}

impl<'pass, 'workspace, 'resources, A: ResourceAdmission + ?Sized>
    SourcePassContext<'pass, 'workspace, 'resources, A>
{
    pub(in crate::codec) fn new(
        account: &'pass dyn ScratchAccount,
        memory: &'workspace ScopedMemory<'resources, A>,
        offset: usize,
    ) -> Result<ControlFlow<(), Self>, SourceError<A::Error, std::convert::Infallible>> {
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let residency = memory.reserve(size_of::<Self>() as u64);
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let residency = residency.map_err(|source| SourceError::Admission { offset, source })?;
        Ok(ControlFlow::Continue(
            Self::builder()
                .context(SourceContext::charged(account))
                .residency(residency)
                .build(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::charged_pass::ChargedPass;
    use super::*;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::cell::RefCell;

    #[test]
    fn context_state_is_admitted_together_with_its_live_account() {
        let account_bytes = size_of::<ChargedPass<'_, '_, '_, ResourceBounds>>() as u64;
        let context_bytes = size_of::<SourcePassContext<'_, '_, '_, ResourceBounds>>() as u64;
        for extra in [context_bytes - 1, context_bytes] {
            let limit = account_bytes + extra;
            let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
            let memory = ScopedMemory::new(&bounds);
            let failure = RefCell::new(None);
            let ControlFlow::Continue(account) =
                ChargedPass::new(&memory, 7, &failure, None, None).unwrap()
            else {
                panic!("unexpected source stop");
            };
            let context = SourcePassContext::new(&account, &memory, 7);
            if extra == context_bytes {
                let ControlFlow::Continue(context) = context.unwrap() else {
                    panic!("unexpected source stop");
                };
                assert_eq!(memory.retained_bytes(), account_bytes + context_bytes);
                assert!(context.context.admit_entries(0).is_ok());
                drop(context);
            } else {
                assert!(matches!(context, Err(SourceError::Admission {
                    offset: 7,
                    source: ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
                }) if actual == limit && attempted == account_bytes + context_bytes));
            }
            assert_eq!(memory.retained_bytes(), account_bytes);
            drop(account);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}
