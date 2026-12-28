use std::ops::ControlFlow;

use super::{SourcePosition, SourceReplay, SourceReplayError, SourceReplayToken};

pub(super) fn scoped_fallible_replay<E: From<SourceReplayError>>(
    owner: &dyn SourceReplay,
    replay: &SourceReplayToken<'_>,
    operation: impl FnOnce(SourcePosition) -> Result<ControlFlow<()>, E>,
) -> Result<ControlFlow<()>, E> {
    if !replay.is_for(owner) {
        return Err(SourceReplayError::ForeignOwner {
            position: replay.position(),
        }
        .into());
    }
    operation(replay.position())
}

#[cfg(test)]
mod tests {
    use crate::{
        BufferedSourceError, SourceNode, SourcePosition, SourceProvider, SourceReplay,
        SourceReplayError, SourceReplayToken, SourceSequence, SourceSequenceProvider,
        SourceVisitor,
    };
    use std::cell::Cell;
    use std::ops::ControlFlow;

    #[derive(Debug, Default)]
    struct Provider(Cell<usize>);

    impl SourceProvider for Provider {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            self.0.set(self.0.get() + 1);
            visitor(SourceNode::Null)
        }
    }
    impl SourceSequenceProvider for Provider {
        fn visit_element_positions(
            &self,
            visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(SourcePosition::new(0))
        }
    }

    #[test]
    fn foreign_authority_and_missing_capability_refuse_before_provider_or_sink() {
        let provider = Provider::default();
        let original = SourceSequence::new(&provider);
        let foreign = SourceSequence::new(&provider);
        let mut effects = 0;
        let mut visitor = |_: SourceNode<'_>| {
            effects += 1;
            ControlFlow::Continue(())
        };
        assert_eq!(
            foreign.visit_buffered_source_position(
                SourceReplayToken::new(&original, SourcePosition::new(7)),
                &mut visitor
            ),
            Err(BufferedSourceError::Replay(
                SourceReplayError::ForeignOwner {
                    position: SourcePosition::new(7)
                }
            ))
        );
        assert_eq!(
            original.visit_buffered_source_position(
                SourceReplayToken::new(&original, SourcePosition::new(0)),
                &mut visitor
            ),
            Err(BufferedSourceError::Acquisition(
                crate::BufferedAcquisitionError::Unavailable {
                    position: SourcePosition::new(0)
                }
            ))
        );
        assert_eq!(provider.0.get(), 0);
        assert_eq!(effects, 0);
        assert!(
            original
                .visit_element_occurrences(&mut |value| {
                    assert!(matches!(
                        value.visit_buffered_source_root(&mut |_| panic!(
                            "unavailable capability has no effect"
                        )),
                        Err(BufferedSourceError::Acquisition(
                            crate::BufferedAcquisitionError::Unavailable { .. }
                        ))
                    ));
                    ControlFlow::Continue(())
                })
                .is_continue()
        );
        assert_eq!(provider.0.get(), 0);
    }
}
