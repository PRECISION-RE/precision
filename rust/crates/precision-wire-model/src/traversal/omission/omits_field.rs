use super::FieldOmission;
use crate::traversal::root_scope::record_fault;
use crate::{ProjectionError, WireNode, WireValue, project};
use std::ops::ControlFlow;

/// Tests an audited omission predicate without retaining the normalized field.
///
/// # Errors
/// Original root or sequence producer protocol refusal.
pub fn omits_field(
    value: &dyn WireValue,
    predicate: FieldOmission,
) -> Result<bool, ProjectionError> {
    let mut omit = false;
    project(value, &mut |node| {
        match (predicate, node) {
            (FieldOmission::AbsentOption, _) => omit = value.is_absent_option(),
            (FieldOmission::EmptySequence, WireNode::Sequence(sequence)) => {
                let mut found = false;
                let produced = sequence.visit_elements(&mut |_| {
                    if found {
                        record_fault(ProjectionError::ContinueAfterStop);
                    }
                    found = true;
                    ControlFlow::Break(())
                });
                match (found, produced) {
                    (false, ControlFlow::Continue(())) => omit = true,
                    (false, ControlFlow::Break(())) => {
                        record_fault(ProjectionError::ProducerStopped);
                    }
                    (true, ControlFlow::Continue(())) => {
                        record_fault(ProjectionError::ContinueAfterStop);
                    }
                    (true, ControlFlow::Break(())) => {}
                }
            }
            _ => {}
        }
        ControlFlow::Continue(())
    })?;
    Ok(omit)
}

/// Tests omission under the original account, preserving an enclosing stop.
///
/// # Errors
/// Original admission or producer protocol refusal.
pub fn omits_field_in(
    context: &crate::SourceContext<'_>,
    value: &dyn WireValue,
    predicate: FieldOmission,
) -> Result<ControlFlow<(), bool>, ProjectionError> {
    if crate::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut omit = false;
    let mut consumer = |node: WireNode<'_>| {
        match (predicate, node) {
            (FieldOmission::AbsentOption, _) => omit = value.is_absent_option(),
            (FieldOmission::EmptySequence, WireNode::Sequence(sequence)) => {
                let mut found = false;
                let mut find = |_: WireNode<'_>| {
                    found = true;
                    Ok::<_, std::convert::Infallible>(ControlFlow::Break(()))
                };
                if crate::projection_checkpoint()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let reservation = context.reserve(
                    1,
                    (size_of_val(&find)
                        + size_of::<bool>()
                        + size_of::<crate::ScratchGrant<'_>>()
                        + size_of::<Result<crate::ScratchGrant<'_>, crate::ScratchRefusal>>())
                        as u64,
                );
                if crate::projection_checkpoint()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let _reservation = reservation.map_err(ProjectionError::from)?;
                let visited = crate::try_visit_elements_in(context, sequence, &mut find).map_err(
                    |failure| match failure {
                        crate::ProjectionVisitError::Projection { source } => source,
                        crate::ProjectionVisitError::Visitor { source } => match source {},
                    },
                )?;
                if crate::projection_checkpoint()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                omit = matches!(visited, crate::Projection::Completed) && !found;
            }
            _ => {}
        }
        Ok(ControlFlow::Continue(()))
    };
    let reservation = context.reserve(
        1,
        (size_of_val(&consumer)
            + size_of::<bool>()
            + size_of::<crate::ScratchGrant<'_>>()
            + size_of::<Result<crate::ScratchGrant<'_>, crate::ScratchRefusal>>()) as u64,
    );
    if crate::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _reservation = reservation.map_err(ProjectionError::from)?;
    let projected =
        crate::try_project_in(context, value, &mut consumer).map_err(|failure| match failure {
            crate::ProjectionVisitError::Projection { source }
            | crate::ProjectionVisitError::Visitor { source } => source,
        })?;
    match projected {
        crate::Projection::Completed => Ok(ControlFlow::Continue(omit)),
        crate::Projection::Stopped => Ok(ControlFlow::Break(())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;
    use crate::{NodeVisitor, WireSequence};

    #[derive(Debug)]
    struct IgnoresStop;
    impl WireValue for IgnoresStop {
        fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            visitor(WireNode::Sequence(self))
        }
    }
    impl WireSequence for IgnoresStop {
        fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            let _ = visitor(WireNode::Null);
            let _ = visitor(WireNode::Null);
            ControlFlow::Continue(())
        }
    }

    #[test]
    fn admitted_omission_distinguishes_local_search_and_enclosing_stop() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = crate::SourceContext::charged(&account);
        assert_eq!(
            omits_field_in(&context, &Vec::<u8>::new(), FieldOmission::EmptySequence),
            Ok(ControlFlow::Continue(true))
        );
        assert_eq!(
            omits_field_in(&context, &vec![1u8], FieldOmission::EmptySequence),
            Ok(ControlFlow::Continue(false))
        );
        assert!(matches!(
            omits_field_in(&context, &IgnoresStop, FieldOmission::EmptySequence),
            Err(ProjectionError::ContinueAfterStop)
        ));
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert_eq!(
                omits_field_in(&context, &vec![1u8], FieldOmission::EmptySequence),
                Ok(ControlFlow::Break(()))
            );
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(error)) if error.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn admitted_omission_refusal_precedes_projection() {
        let account = LimitedScratchAccount::new(1);
        let context = crate::SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        assert!(matches!(
            omits_field_in(&context, &vec![1u8], FieldOmission::EmptySequence),
            Err(ProjectionError::Scratch(_))
        ));
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn enclosing_stop_during_omission_admission_precedes_refusal_and_delivery() {
        #[derive(Debug)]
        struct StoppingAccount<'a> {
            capture: &'a crate::TypedFailureCapture,
            refuse: bool,
        }
        impl crate::ScratchAccount for StoppingAccount<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, crate::ScratchRefusal> {
                assert_eq!(self.capture.capture(), Ok(true));
                if self.refuse {
                    Err(crate::ScratchRefusal)
                } else {
                    Ok(crate::SourceScratchReceipt::raw())
                }
            }
            fn release(&self, _: crate::ReleaseToken, _: u64, _: u64) {}
            fn admit_entries(&self, _: u64) -> Result<(), crate::ScratchRefusal> {
                Ok(())
            }
        }
        #[derive(Debug)]
        struct NeverDelivered;
        impl WireValue for NeverDelivered {
            fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
                panic!("root after stop")
            }
        }
        for refuse in [false, true] {
            let outcome = crate::with_typed_failure_scope(|capture| {
                let account = StoppingAccount { capture, refuse };
                let context = crate::SourceContext::charged(&account);
                assert_eq!(
                    omits_field_in(&context, &NeverDelivered, FieldOmission::AbsentOption),
                    Ok(ControlFlow::Break(()))
                );
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(error)) if error.kind() == std::io::ErrorKind::Interrupted)
            );
        }
    }

    #[test]
    fn normalized_none_empty_and_present_values_use_the_declared_predicate() {
        assert_eq!(
            omits_field(&None::<u8>, FieldOmission::AbsentOption),
            Ok(true)
        );
        assert_eq!(
            omits_field(&Some(1u8), FieldOmission::AbsentOption),
            Ok(false)
        );
        assert_eq!(
            omits_field(&Vec::<u8>::new(), FieldOmission::EmptySequence),
            Ok(true)
        );
        assert_eq!(
            omits_field(&vec![1u8], FieldOmission::EmptySequence),
            Ok(false)
        );
        assert_eq!(
            omits_field(&None::<u8>, FieldOmission::EmptySequence),
            Ok(false)
        );
    }

    #[test]
    fn omission_checks_preserve_a_distinct_producer_refusal_and_fresh_reuse() {
        assert_eq!(
            omits_field(&IgnoresStop, FieldOmission::EmptySequence),
            Err(ProjectionError::ContinueAfterStop)
        );
        assert_eq!(
            omits_field(&Vec::<u8>::new(), FieldOmission::EmptySequence),
            Ok(true)
        );
    }

    #[derive(Debug)]
    struct NoRoot;
    impl WireValue for NoRoot {
        fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
    }
    #[derive(Debug, Clone, Copy)]
    enum NestedOrder {
        BeforeStopViolation,
        AfterStopViolation,
    }
    #[derive(Debug)]
    struct NestedRefusal(NestedOrder);
    impl WireValue for NestedRefusal {
        fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            visitor(WireNode::Sequence(self))
        }
    }
    impl WireSequence for NestedRefusal {
        fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            if matches!(self.0, NestedOrder::BeforeStopViolation) {
                let _ = crate::visit_child(&NoRoot, visitor);
            }
            let _ = visitor(WireNode::Null);
            let _ = visitor(WireNode::Null);
            if matches!(self.0, NestedOrder::AfterStopViolation) {
                let _ = crate::visit_child(&NoRoot, visitor);
            }
            ControlFlow::Continue(())
        }
    }
    #[test]
    fn nested_and_local_protocol_causes_keep_their_original_order() {
        assert_eq!(
            omits_field(
                &NestedRefusal(NestedOrder::BeforeStopViolation),
                FieldOmission::EmptySequence
            ),
            Err(ProjectionError::ZeroRoot)
        );
        assert_eq!(
            omits_field(
                &NestedRefusal(NestedOrder::AfterStopViolation),
                FieldOmission::EmptySequence
            ),
            Err(ProjectionError::ContinueAfterStop)
        );
        assert_eq!(
            omits_field(&Vec::<u8>::new(), FieldOmission::EmptySequence),
            Ok(true)
        );
    }

    #[derive(Debug, Clone, Copy)]
    enum AbsentProtocol {
        Zero,
        Repeated,
        Stopped,
    }
    impl WireValue for AbsentProtocol {
        fn is_absent_option(&self) -> bool {
            true
        }
        fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            match self {
                Self::Zero => ControlFlow::Continue(()),
                Self::Repeated => {
                    let _ = visitor(WireNode::Null);
                    visitor(WireNode::Null)
                }
                Self::Stopped => ControlFlow::Break(()),
            }
        }
    }
    #[test]
    fn semantic_absence_never_bypasses_the_checked_producer_protocol() {
        for (producer, expected) in [
            (AbsentProtocol::Zero, ProjectionError::ZeroRoot),
            (AbsentProtocol::Repeated, ProjectionError::RepeatedRoot),
            (AbsentProtocol::Stopped, ProjectionError::ProducerStopped),
        ] {
            assert_eq!(
                omits_field(&producer, FieldOmission::AbsentOption),
                Err(expected)
            );
        }
        assert_eq!(
            omits_field(&None::<u8>, FieldOmission::AbsentOption),
            Ok(true)
        );
        assert_eq!(
            omits_field(&Some(None::<u8>), FieldOmission::AbsentOption),
            Ok(false)
        );
    }
}
