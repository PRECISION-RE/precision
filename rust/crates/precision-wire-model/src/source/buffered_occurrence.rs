use std::ops::ControlFlow;

use super::{BufferedSourceError, SourceOccurrence, SourceVisitor};

pub(super) fn project_buffered_occurrence(
    occurrence: SourceOccurrence<'_>,
    visitor: &mut SourceVisitor<'_>,
) -> Result<ControlFlow<()>, BufferedSourceError> {
    super::buffered::acquire_source(&occurrence, &mut |source| visitor(source.node()))
        .map(ControlFlow::from)
}

#[cfg(test)]
mod tests {
    use crate::{
        BufferedSourceError, ProjectionError, SourceNode, SourcePosition, SourceProvider,
        SourceSequence, SourceSequenceProvider, SourceVisitor,
    };
    use std::ops::ControlFlow;

    #[derive(Debug, Clone, Copy)]
    enum Fault {
        Zero,
        Repeated,
        ContinueAfterStop,
    }

    impl SourceProvider for Fault {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("buffered acquisition has a distinct entrance")
        }
        fn visit_buffered_source_position(
            &self,
            _: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> Result<ControlFlow<()>, BufferedSourceError> {
            match self {
                Self::Zero => Ok(ControlFlow::Continue(())),
                Self::Repeated => {
                    let _ = visitor(SourceNode::Null);
                    let _ = visitor(SourceNode::Null);
                    Ok(ControlFlow::Continue(()))
                }
                Self::ContinueAfterStop => {
                    let _ = visitor(SourceNode::Null);
                    Ok(ControlFlow::Continue(()))
                }
            }
        }
    }
    impl SourceSequenceProvider for Fault {
        fn visit_element_positions(
            &self,
            visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(SourcePosition::new(0))
        }
    }

    #[test]
    fn checked_acquisition_refuses_zero_repeated_and_ignored_stop_without_second_effect() {
        for (provider, expected, stop, count) in [
            (Fault::Zero, ProjectionError::ZeroRoot, false, 0),
            (Fault::Repeated, ProjectionError::RepeatedRoot, false, 1),
            (
                Fault::ContinueAfterStop,
                ProjectionError::ContinueAfterStop,
                true,
                1,
            ),
        ] {
            let scope = SourceSequence::new(&provider);
            let mut effects = 0;
            assert!(
                scope
                    .visit_element_occurrences(&mut |value| {
                        assert_eq!(
                            value.visit_buffered_source_root(&mut |_| {
                                effects += 1;
                                if stop {
                                    ControlFlow::Break(())
                                } else {
                                    ControlFlow::Continue(())
                                }
                            }),
                            Err(BufferedSourceError::Protocol(expected))
                        );
                        ControlFlow::Continue(())
                    })
                    .is_continue()
            );
            assert_eq!(effects, count);
        }
    }
}
