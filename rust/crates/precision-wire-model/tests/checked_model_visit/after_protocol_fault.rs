use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_fixtures::model_projection::try_project_model_source;
use precision_wire_model::{
    ModelProjectionError, ModelVisitError, NodeVisitor, ProjectionError, SourceContext, SourceNode,
    WireNode, WireValue, project, visit_child,
};

use super::zero_root::ZeroRoot;

#[derive(Debug)]
struct AfterProtocolFault;

impl WireValue for AfterProtocolFault {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        let stopped = visitor(WireNode::Null);
        assert!(stopped.is_break());
        let nested = try_project_model_source::<bool, Infallible>(
            &SourceContext::refusing(),
            SourceNode::Boolean(true),
            &mut |_| panic!("pending protocol fault must prevent nested work"),
        );
        assert!(matches!(
            nested,
            Err(ModelVisitError::Model(ModelProjectionError::Protocol {
                source: ProjectionError::ZeroRoot,
            }))
        ));
        stopped
    }
}

#[test]
fn pending_protocol_fault_precedes_new_frame_admission() {
    let result = project(&AfterProtocolFault, &mut |_| {
        assert!(visit_child(&ZeroRoot, &mut |_| ControlFlow::Continue(())).is_break());
        ControlFlow::Break(())
    });
    assert_eq!(result, Err(ProjectionError::ZeroRoot));
    assert_eq!(
        precision_wire_model::projection_checkpoint().unwrap(),
        ControlFlow::Continue(())
    );
}
