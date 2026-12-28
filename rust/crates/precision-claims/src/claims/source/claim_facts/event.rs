use std::{error::Error, ops::ControlFlow};

use precision_wire_model::{
    ProjectionError, ScratchGrant, ScratchRefusal, SourceContext, SourceNode, WireValue,
};

use super::super::{error::ContentProjectionError, read_claim_keys};
use super::checkpoint;
use crate::{ClaimId, ClaimSourceFacts, ClaimSourceFactsError, ClaimSourceFactsVisitor, Element};

pub(super) fn deliver<VisitorError: Error + 'static>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    visitor: &mut ClaimSourceFactsVisitor<'_, VisitorError>,
    wire: &dyn WireValue,
    mut report: impl FnMut(ClaimSourceFactsError<VisitorError>) -> ControlFlow<()>,
) -> ControlFlow<()> {
    macro_rules! checked {
        ($outcome:expr) => {
            match $outcome {
                Ok(value) => value,
                Err(source) => return report(source.into()),
            }
        };
    }
    if checked!(checkpoint::<VisitorError>()).is_break() {
        return ControlFlow::Break(());
    }
    let setup_bytes = checked!(
        const {
            precision_wire_model::checked_workspace_size(
                0,
                &[
                    size_of::<Result<u64, ProjectionError>>(),
                    size_of::<u64>(),
                    size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
                    size_of::<ScratchGrant<'_>>(),
                    size_of::<Result<ControlFlow<(), (ClaimId, Element)>, ContentProjectionError>>(
                    ),
                    size_of::<(ClaimId, Element)>(),
                ],
            )
        }
        .map_err(ContentProjectionError::from)
    );
    let setup = context.reserve(1, setup_bytes);
    if checked!(checkpoint::<VisitorError>()).is_break() {
        return ControlFlow::Break(());
    }
    let setup = checked!(setup.map_err(ContentProjectionError::from));
    let facts_bytes = checked!(
        const {
            precision_wire_model::checked_workspace_size(
                0,
                &[size_of::<ClaimSourceFacts>(), size_of::<ScratchGrant<'_>>()],
            )
        }
        .map_err(ContentProjectionError::from)
    );
    let facts_memory = context.reserve(1, facts_bytes);
    if checked!(checkpoint::<VisitorError>()).is_break() {
        return ControlFlow::Break(());
    }
    let facts_memory = checked!(facts_memory.map_err(ContentProjectionError::from));
    let ControlFlow::Continue((id, element)) = checked!(read_claim_keys(context, source)) else {
        return ControlFlow::Break(());
    };
    let facts = ClaimSourceFacts::from_validated(id, element);
    drop(setup);
    if checked!(checkpoint::<VisitorError>()).is_break() {
        return ControlFlow::Break(());
    }
    let outcome = match visitor(&facts, wire) {
        Ok(flow) => flow,
        Err(source) => {
            let outcome = report(ClaimSourceFactsError::Visitor(source));
            drop(facts_memory);
            return outcome;
        }
    };
    drop(facts_memory);
    if checked!(checkpoint::<VisitorError>()).is_break() {
        return ControlFlow::Break(());
    }
    outcome
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, convert::Infallible, ops::ControlFlow};

    use precision_wire_model::{
        ReleaseToken, ScratchAccount, ScratchRefusal, SourceContext, SourceNode,
        SourceScratchReceipt,
    };

    #[derive(Debug)]
    struct Account(Cell<usize>);

    impl ScratchAccount for Account {
        fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            self.0.set(self.0.get() + 1);
            Err(ScratchRefusal)
        }
        fn release(&self, _: ReleaseToken, _: u64, _: u64) {
            panic!("an unadmitted grant cannot be released");
        }
        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }

    #[test]
    fn prior_typed_stop_prevents_event_admission_and_delivery() {
        let account = Account(Cell::new(0));
        let context = SourceContext::charged(&account);
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let result = super::deliver::<Infallible>(
                &context,
                SourceNode::Null,
                &mut |_, _| panic!("facts visitor after stop"),
                &true,
                |_| panic!("reported failure after original stop"),
            );
            assert_eq!(result, ControlFlow::Break(()));
            assert_eq!(account.0.get(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted
        ));
    }
}
