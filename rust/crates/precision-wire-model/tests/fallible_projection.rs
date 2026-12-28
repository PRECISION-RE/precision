//! Fallible wire and acquired-model consumers preserve first causes and scoped reuse.
#![cfg(test)]
#![forbid(unsafe_code)]

use precision_fixtures::model_projection::try_project_model_acquired_source;
use precision_wire_model::{
    BufferedSource, BufferedSourceError, ModelOperation, ModelProjectionError, ModelVisitError,
    ModelVisitor, NodeVisitor, Projection, ProjectionError, ProjectionVisitError, SourceContext,
    SourceModel, SourceNode, SourceValue, SourceVisitor, WireNode, WireValue, acquire_source,
    project, try_project, visit_child,
};
use std::convert::Infallible;
use std::ops::ControlFlow;

#[derive(Debug)]
struct Zero;
impl WireValue for Zero {
    fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}

#[derive(Debug, Clone, Copy)]
enum Timing {
    Before,
    After,
    Reenter,
    Unwind,
}

#[derive(Debug)]
struct Producer(Timing);
impl WireValue for Producer {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        if matches!(self.0, Timing::Before) {
            assert!(visit_child(&Zero, &mut |_| ControlFlow::Continue(())).is_break());
        }
        let flow = visitor(WireNode::Unsigned(1));
        match self.0 {
            Timing::Before => {}
            Timing::After => {
                assert!(visit_child(&Zero, &mut |_| ControlFlow::Continue(())).is_break());
            }
            Timing::Reenter => {
                let mut effects = 0;
                assert_eq!(
                    project(&1_u8, &mut |_| {
                        effects += 1;
                        ControlFlow::Continue(())
                    })
                    .unwrap(),
                    Projection::Stopped
                );
                assert_eq!(effects, 0);
            }
            Timing::Unwind => panic!("producer unwind after typed consumer refusal"),
        }
        flow
    }
}

fn caller_error() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        String::from_utf8(vec![0xff]).unwrap_err(),
    )
}
fn assert_original_caller(error: &std::io::Error) {
    assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
    assert_eq!(
        error
            .get_ref()
            .unwrap()
            .downcast_ref::<std::string::FromUtf8Error>()
            .unwrap()
            .as_bytes(),
        &[0xff]
    );
}

#[test]
fn standalone_wire_consumer_retains_original_error_across_late_fault_and_reentry() {
    for timing in [Timing::After, Timing::Reenter] {
        let mut effects = 0;
        let error = try_project(&Producer(timing), &mut |_| {
            effects += 1;
            Err(caller_error())
        })
        .unwrap_err();
        let ProjectionVisitError::Visitor { source } = error else {
            panic!("original caller: {error:?}")
        };
        assert_original_caller(&source);
        assert_eq!(effects, 1);
        assert_eq!(
            try_project(&7_u8, &mut |_| Ok::<_, Infallible>(ControlFlow::Continue(
                ()
            )))
            .unwrap(),
            Projection::Completed
        );
    }
}

#[test]
fn earlier_wire_protocol_fault_blocks_consumer_before_its_error() {
    let mut effects = 0;
    let error = try_project(&Producer(Timing::Before), &mut |_| {
        effects += 1;
        Err(caller_error())
    })
    .unwrap_err();
    assert!(matches!(
        error,
        ProjectionVisitError::Projection {
            source: ProjectionError::ZeroRoot
        }
    ));
    assert_eq!(effects, 0);
    assert_eq!(
        project(&7_u8, &mut |_| ControlFlow::Continue(())).unwrap(),
        Projection::Completed
    );
}

#[test]
fn fallible_wire_stop_and_unwind_leave_a_fresh_root_usable() {
    assert_eq!(
        try_project(&7_u8, &mut |_| Ok::<_, Infallible>(ControlFlow::Break(()))).unwrap(),
        Projection::Stopped
    );
    assert!(
        std::panic::catch_unwind(|| {
            let _ = try_project(&Producer(Timing::Unwind), &mut |_| {
                Err::<ControlFlow<()>, _>(caller_error())
            });
        })
        .is_err()
    );
    assert_eq!(
        try_project(&7_u8, &mut |_| Ok::<_, Infallible>(ControlFlow::Continue(
            ()
        )))
        .unwrap(),
        Projection::Completed
    );
}

#[derive(Debug)]
struct Numeric;
impl SourceValue for Numeric {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        visitor(SourceNode::Number("1"))
    }
    fn visit_buffered_source_root(
        &self,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, BufferedSourceError> {
        Ok(self.visit_source_root(visitor))
    }
}

struct AcquiredAfter;
impl SourceModel for AcquiredAfter {
    type Error = Infallible;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        _visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match *source {}
    }

    fn with_source(
        _: &ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        _: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        panic!("acquired operation required")
    }
    fn with_acquired_source(
        _: &ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        _: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Self::Error>> {
        let flow = visitor(&7_u8);
        assert!(visit_child(&Zero, &mut |_| ControlFlow::Continue(())).is_break());
        Ok(flow.into())
    }
}

#[test]
fn acquired_model_consumer_holds_first_error_through_the_actual_model_return() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let mut observed = false;
    let mut effects = 0;
    assert_eq!(
        acquire_source(&Numeric, &mut |source| {
            let error = try_project_model_acquired_source::<AcquiredAfter, _>(
                &SourceContext::charged(&account),
                source,
                &mut |_| {
                    effects += 1;
                    Err(caller_error())
                },
            )
            .unwrap_err();
            let ModelVisitError::Visitor { source } = error else {
                panic!("original acquired caller: {error:?}")
            };
            assert_original_caller(&source);
            observed = true;
            ControlFlow::Continue(())
        })
        .unwrap(),
        Projection::Completed
    );
    assert!(observed);
    assert_eq!(effects, 1);
    assert_eq!(
        acquire_source(&Numeric, &mut |source| {
            try_project_model_acquired_source::<precision_wire_model::Buffered<u8>, Infallible>(
                &SourceContext::charged(&account),
                source,
                &mut |_| Ok(ControlFlow::Continue(())),
            )
            .unwrap()
            .into()
        })
        .unwrap(),
        Projection::Completed
    );
}

#[test]
fn checked_acquired_call_refuses_before_consumer_effects_without_workspace() {
    let mut effects = 0;
    acquire_source(&Numeric, &mut |source| {
        let result = try_project_model_acquired_source::<
            precision_wire_model::Buffered<u8>,
            Infallible,
        >(&SourceContext::refusing(), source, &mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        });
        assert!(matches!(
            result,
            Err(ModelVisitError::Model(ModelProjectionError::Scratch(
                precision_wire_model::ScratchRefusal
            )))
        ));
        ControlFlow::Continue(())
    })
    .unwrap();
    assert_eq!(effects, 0);
}
