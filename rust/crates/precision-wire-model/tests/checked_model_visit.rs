//! Checked model consumers preserve admission and original caller chronology.
#![cfg(test)]
#![forbid(unsafe_code)]

use std::{
    convert::Infallible,
    io::{Error, ErrorKind},
    num::IntErrorKind,
    ops::ControlFlow,
};

use precision_fixtures::model_projection::try_project_model_source;
use precision_wire_model::{
    ModelOperation, ModelProjectionError, ModelVisitError, ModelVisitor, Projection,
    ScalarSourceError, SourceContext, SourceModel, SourceNode,
};

#[path = "checked_model_visit/after_protocol_fault.rs"]
mod after_protocol_fault;
#[path = "checked_model_visit/after_typed_stop.rs"]
mod after_typed_stop;
#[path = "checked_model_visit/consumer_occurrence.rs"]
mod consumer_occurrence;
#[path = "checked_model_visit/zero_root.rs"]
mod zero_root;

#[derive(Debug)]
struct LateModelFailure;

impl SourceModel for LateModelFailure {
    type Error = Error;
    fn visit_source_failure_diagnostics(
        _: &mut Self::Error,
        _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        Ok(ControlFlow::Continue(()))
    }

    fn with_source(
        _: &ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let _ = visitor(&7_u8);
        Err(ErrorKind::TimedOut.into())
    }
}

#[test]
fn direct_model_validation_finishes_before_its_consumer() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let mut calls = 0;
    let failure = try_project_model_source::<u8, Infallible>(
        &SourceContext::charged(&account),
        SourceNode::Number("256"),
        &mut |_| {
            calls += 1;
            Ok(ControlFlow::Continue(()))
        },
    );
    let Err(ModelVisitError::Model(ModelProjectionError::Domain {
        source: ScalarSourceError::Integer { target, source },
    })) = failure
    else {
        panic!("unexpected direct-model refusal: {failure:?}");
    };
    assert_eq!(target, "u8");
    assert_eq!(source.kind(), &IntErrorKind::PosOverflow);
    assert_eq!(calls, 0);
}

#[test]
fn original_consumer_failure_precedes_a_later_direct_model_failure() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let failure = try_project_model_source::<LateModelFailure, Error>(
        &SourceContext::charged(&account),
        SourceNode::Null,
        &mut |_| Err(ErrorKind::WouldBlock.into()),
    );
    let Err(ModelVisitError::Visitor { source }) = failure else {
        panic!("unexpected direct consumer refusal: {failure:?}");
    };
    assert_eq!(source.kind(), ErrorKind::WouldBlock);
}

#[test]
fn direct_completion_and_local_stop_each_deliver_one_value() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    for stop in [false, true] {
        let mut calls = 0;
        let result = try_project_model_source::<u8, Infallible>(
            &SourceContext::charged(&account),
            SourceNode::Number("7"),
            &mut |_| {
                calls += 1;
                Ok(if stop {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                })
            },
        );
        match result {
            Ok(projected) => assert_eq!(
                projected,
                if stop {
                    Projection::Stopped
                } else {
                    Projection::Completed
                }
            ),
            Err(source) => panic!("unexpected checked direct projection refusal: {source:?}"),
        }
        assert_eq!(calls, 1);
    }
}

#[test]
fn checked_direct_call_refuses_without_a_workspace_before_model_work() {
    let mut calls = 0;
    let result = try_project_model_source::<u8, Infallible>(
        &SourceContext::refusing(),
        SourceNode::Number("7"),
        &mut |_| {
            calls += 1;
            Ok(ControlFlow::Continue(()))
        },
    );
    assert!(matches!(
        result,
        Err(ModelVisitError::Model(ModelProjectionError::Scratch(
            precision_wire_model::ScratchRefusal
        )))
    ));
    assert_eq!(calls, 0);
}
