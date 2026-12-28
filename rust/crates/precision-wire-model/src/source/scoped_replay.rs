use std::ops::ControlFlow;

use super::{SourceProvider, SourceReplay, SourceReplayError, SourceReplayToken, SourceVisitor};
use crate::ProjectionError;
use crate::traversal::root_scope::record_fault;

pub(super) fn scoped_replay(
    owner: &dyn SourceReplay,
    provider: &dyn SourceProvider,
    replay: &SourceReplayToken<'_>,
    visitor: &mut SourceVisitor<'_>,
) -> ControlFlow<()> {
    if !replay.is_for(owner) {
        record_fault(ProjectionError::Replay(SourceReplayError::ForeignOwner {
            position: replay.position(),
        }));
        return ControlFlow::Break(());
    }
    provider.visit_source_position(replay.position(), visitor)
}

#[cfg(test)]
mod tests {
    use crate::{
        Projection, ProjectionError, SourceNode, SourcePosition, SourceProvider, SourceReplay,
        SourceReplayError, SourceReplayToken, SourceSequence, SourceSequenceProvider, SourceValue,
        SourceVisitor, project_source, source_sequence_root,
    };
    use std::error::Error as _;
    use std::ops::ControlFlow;

    #[derive(Debug)]
    struct Original;
    #[derive(Debug)]
    struct Foreign;
    impl SourceProvider for Original {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            visitor(SourceNode::Number("7"))
        }
    }
    impl SourceProvider for Foreign {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            visitor(SourceNode::Number("99"))
        }
    }
    impl SourceSequenceProvider for Original {
        fn visit_element_positions(
            &self,
            visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(SourcePosition::new(0))
        }
    }
    impl SourceSequenceProvider for Foreign {
        fn visit_element_positions(
            &self,
            visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(SourcePosition::new(0))
        }
    }
    #[derive(Debug, bon::Builder)]
    struct Mismatched<'scope> {
        original: &'scope SourceSequence<'scope>,
        target: &'scope SourceSequence<'scope>,
    }
    impl SourceValue for Mismatched<'_> {
        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            let _ = self.target.visit_source_position(
                SourceReplayToken::new(self.original, SourcePosition::new(3)),
                visitor,
            );
            self.target.visit_source_position(
                SourceReplayToken::new(self.original, SourcePosition::new(4)),
                visitor,
            )
        }
    }
    #[derive(Debug)]
    struct Root<'provider>(&'provider dyn SourceSequenceProvider);
    impl SourceValue for Root<'_> {
        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            source_sequence_root(self.0, visitor)
        }
    }

    #[test]
    fn zero_sized_raw_providers_get_distinct_scope_identity_and_first_foreign_cause() {
        let original: &'static Original = Box::leak(Box::new(Original));
        let foreign: &'static Foreign = Box::leak(Box::new(Foreign));
        assert!(std::ptr::addr_eq(original, foreign));
        let original_scope = SourceSequence::new(original);
        let foreign_scope = SourceSequence::new(foreign);
        assert!(!std::ptr::addr_eq(
            &raw const original_scope,
            &raw const foreign_scope
        ));
        assert!(
            !SourceReplayToken::new(&original_scope, SourcePosition::new(0)).is_for(&foreign_scope)
        );
        let mismatched = Mismatched::builder()
            .original(&original_scope)
            .target(&foreign_scope)
            .build();
        let mut effects = 0;
        let error = project_source(&mismatched, &mut |_| {
            effects += 1;
            ControlFlow::Continue(())
        })
        .unwrap_err();
        assert_eq!(
            error,
            ProjectionError::Replay(SourceReplayError::ForeignOwner {
                position: SourcePosition::new(3)
            })
        );
        assert_eq!(
            error.source().unwrap().downcast_ref::<SourceReplayError>(),
            Some(&SourceReplayError::ForeignOwner {
                position: SourcePosition::new(3)
            })
        );
        assert_eq!(effects, 0);
        assert_eq!(
            project_source(&Root(original), &mut |_| {
                effects += 1;
                ControlFlow::Continue(())
            })
            .unwrap(),
            Projection::Completed
        );
        assert_eq!(effects, 1);
    }
}
