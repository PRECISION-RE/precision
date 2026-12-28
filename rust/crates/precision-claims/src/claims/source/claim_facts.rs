use std::{error::Error, ops::ControlFlow};

use precision_wire_model::{Projection, SourceContext, SourceNode};

use crate::{Claim, ClaimSourceFactsError, ClaimSourceFactsVisitor};

use super::error::ContentProjectionError;

mod event;
mod projection;

pub(in crate::claims) fn with_claim_facts<VisitorError: Error + 'static>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    visitor: &mut ClaimSourceFactsVisitor<'_, VisitorError>,
) -> Result<Projection, ClaimSourceFactsError<VisitorError>> {
    if checkpoint::<VisitorError>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let bytes = projection::return_bytes::<VisitorError>().map_err(ContentProjectionError::from)?;
    let frame = context.reserve(1, bytes);
    if checkpoint::<VisitorError>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let frame = frame.map_err(ContentProjectionError::from)?;
    projection::run(context, source, visitor, frame)
}

fn checkpoint<VisitorError: Error + 'static>()
-> Result<ControlFlow<()>, ClaimSourceFactsError<VisitorError>> {
    precision_wire_model::model_projection_checkpoint::<
        <Claim as precision_wire_model::SourceModel>::Error,
    >()
    .map_err(ClaimSourceFactsError::Model)
}

fn select_failure<VisitorError: Error + 'static>(
    capture: &precision_wire_model::TypedFailureCapture,
    source: ClaimSourceFactsError<VisitorError>,
) -> Result<ControlFlow<()>, ClaimSourceFactsError<VisitorError>> {
    if checkpoint::<VisitorError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    match capture.capture() {
        Ok(true) => Err(source),
        Ok(false) => Ok(ControlFlow::Break(())),
        Err(source) => Err(ContentProjectionError::from(source).into()),
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, convert::Infallible, ops::ControlFlow};

    use precision_wire_model::{
        Projection, ReleaseToken, ScratchAccount, ScratchRefusal, SourceContext, SourceNode,
        SourceScratchReceipt,
    };

    #[derive(Debug, bon::Builder)]
    struct Account {
        #[builder(default)]
        denied: Cell<bool>,
        #[builder(default)]
        attempts: Cell<usize>,
        #[builder(default)]
        retained: Cell<u64>,
    }

    impl ScratchAccount for Account {
        fn reserve(&self, count: u64, size: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            self.attempts.set(self.attempts.get() + 1);
            if self.denied.get() {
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
    fn prior_typed_stop_prevents_claim_facts_admission() {
        let account = Account::builder().build();
        let context = SourceContext::charged(&account);
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let projected =
                super::with_claim_facts::<Infallible>(&context, SourceNode::Null, &mut |_, _| {
                    panic!("claim facts visitor after stop")
                });
            assert!(matches!(projected, Ok(Projection::Stopped)));
            assert_eq!(account.attempts.get(), 0);
            Err::<ControlFlow<()>, _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted
        ));
    }

    #[test]
    fn frame_refusal_keeps_sibling_and_allows_later_model_validation() {
        let account = Account::builder().build();
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        account.denied.set(true);
        let outcome =
            super::with_claim_facts::<Infallible>(&context, SourceNode::Null, &mut |_, _| {
                panic!("facts visitor after refusal")
            });
        assert!(matches!(
            outcome,
            Err(crate::ClaimSourceFactsError::Fields(
                super::ContentProjectionError::Scratch(_)
            ))
        ));
        assert_eq!(account.attempts.get(), 2);
        assert_eq!(account.retained.get(), 1);
        account.denied.set(false);
        let outcome =
            super::with_claim_facts::<Infallible>(&context, SourceNode::Null, &mut |_, _| {
                panic!("facts visitor for invalid shape")
            });
        assert!(matches!(
            outcome,
            Err(crate::ClaimSourceFactsError::Model(_))
        ));
        assert_eq!(account.retained.get(), 1);
        drop(sibling);
        assert_eq!(account.retained.get(), 0);
    }
}
