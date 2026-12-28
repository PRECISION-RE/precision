use std::cell::Cell;
use std::convert::Infallible;
use std::io::{Error, ErrorKind};
use std::ops::ControlFlow;

use precision_fixtures::{
    SourceScratchAccount,
    model_projection::{project_model_source, try_project_model_source},
};
use precision_wire_model::{
    ModelProjectionError, ModelVisitError, ProjectionError, ReleaseToken, ScratchAccount,
    ScratchRefusal, SourceContext, SourceNode, SourceScratchReceipt, source_sequence_root,
    try_project_local_model_action, visit_child, visit_source_element_identities,
    with_source_occurrence,
};

#[path = "indexed_source.rs"]
mod indexed_source;
use super::zero_root;

#[test]
fn a_fault_created_by_the_model_consumer_keeps_its_original_occurrence() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(32, 1).unwrap();
    let mut visited = 0;
    let mut observed = false;
    let _ = source_sequence_root(&indexed_source::IndexedSource, &mut |node| {
        let SourceNode::Sequence(sequence) = node else {
            panic!("fixture source is a sequence")
        };
        let _ = visit_source_element_identities(sequence, &mut |_| {
            visited += 1;
            if visited == 1 {
                return Ok::<_, Infallible>(ControlFlow::Continue(()));
            }
            let result = try_project_model_source::<u8, Error>(
                &context,
                SourceNode::Number("7"),
                &mut |_| {
                    assert!(
                        visit_child(&zero_root::ZeroRoot, &mut |_| ControlFlow::Continue(()))
                            .is_break()
                    );
                    Err(Error::from(ErrorKind::Interrupted))
                },
            );
            assert!(
                matches!(
                    result,
                    Err(ModelVisitError::Model(ModelProjectionError::Occurrence {
                        index: 1,
                        source: ProjectionError::ZeroRoot,
                    }))
                ),
                "consumer's first fault lost its occurrence: {result:?}"
            );
            observed = true;
            Ok(ControlFlow::Break(()))
        });
        ControlFlow::Break(())
    });
    assert_eq!(visited, 2);
    assert!(observed);
    assert_eq!(account.retained(), 32);
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

#[derive(Debug)]
struct LocalReleaseFault {
    memory: SourceScratchAccount,
    first_scope: Cell<bool>,
}

impl ScratchAccount for LocalReleaseFault {
    fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
        Some(ControlFlow::Continue(()))
    }

    fn reserve(&self, count: u64, size: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
        self.memory.reserve(count, size)
    }

    fn release(&self, token: ReleaseToken, count: u64, size: u64) {
        self.memory.release(token, count, size);
    }

    fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
        self.memory.admit_entries(count)
    }

    fn with_local_scratch(
        &self,
        bytes: u64,
        resume: &mut dyn FnMut(),
    ) -> Result<(), ScratchRefusal> {
        let inject_at_release = self.first_scope.replace(false);
        self.memory.with_local_scratch(bytes, resume)?;
        if inject_at_release {
            with_source_occurrence(17, || {
                assert!(
                    visit_child(&zero_root::ZeroRoot, &mut |_| ControlFlow::Continue(()))
                        .is_break()
                );
            });
        }
        Ok(())
    }
}

#[test]
fn local_model_release_retains_the_first_fault_occurrence() {
    for prepared in [false, true] {
        let account = LocalReleaseFault {
            memory: SourceScratchAccount::new(u64::MAX),
            first_scope: Cell::new(true),
        };
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let mut effects = 0;
        let mut consume = |_: &dyn precision_wire_model::WireValue| {
            effects += 1;
            ControlFlow::Continue(())
        };
        let source = SourceNode::Number("7");
        let result = if prepared {
            project_model_source::<u8>(&context, source, &mut consume)
                .map_err(ModelVisitError::from)
        } else {
            try_project_local_model_action::<u8, Infallible>(
                &context,
                source,
                &mut |_, _, visitor| Ok(visitor(&7_u8).into()),
                &mut |value| Ok(consume(value)),
            )
        };
        assert!(
            matches!(
                result,
                Err(ModelVisitError::Model(ModelProjectionError::Occurrence {
                    index: 17,
                    source: ProjectionError::ZeroRoot,
                }))
            ),
            "{result:?}"
        );
        assert_eq!(effects, 1);
        assert_eq!(account.memory.retained(), 32);
        drop(sibling);
        assert_eq!(account.memory.retained(), 0);
    }
}
