use precision_wire_model as wire_model;
use std::convert::Infallible;
use std::io::{Error, ErrorKind};
use std::ops::ControlFlow;

use precision_fixtures::model_projection::try_project_model_source;
use precision_wire_model::{
    ModelOperation, ModelVisitError, ModelVisitor, Projection, SourceContext, SourceModel,
    SourceNode,
};

#[path = "../support/numeric_source.rs"]
mod source;

struct AfterTypedStop;

impl SourceModel for AfterTypedStop {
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
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let stopped = visitor(&true);
        assert!(stopped.is_break());
        let nested = try_project_model_source::<bool, Infallible>(
            &SourceContext::refusing(),
            SourceNode::Boolean(true),
            &mut |_| panic!("pending caller stop must prevent nested work"),
        );
        assert_eq!(nested.unwrap(), Projection::Stopped);
        let calls = std::cell::Cell::new(0);
        let routed = precision_wire_model::project_model_value::<u8, _>(
            &SourceContext::refusing(),
            &source::Source::new(&calls, "7"),
            &mut |_| panic!("pending caller stop must prevent provider routing"),
        );
        assert_eq!(routed.unwrap(), Projection::Stopped);
        assert_eq!(calls.get(), 0);
        Ok(stopped.into())
    }
}

#[test]
fn pending_caller_failure_precedes_new_frame_admission() {
    let account = precision_fixtures::SourceScratchAccount::new(4096);
    let result = try_project_model_source::<AfterTypedStop, Error>(
        &SourceContext::charged(&account),
        SourceNode::Null,
        &mut |_| Err(Error::from(ErrorKind::WouldBlock)),
    );
    assert!(matches!(
        result,
        Err(ModelVisitError::Visitor { source }) if source.kind() == ErrorKind::WouldBlock
    ));
    assert_eq!(account.retained(), 0);
    assert_eq!(
        precision_wire_model::projection_checkpoint().unwrap(),
        ControlFlow::Continue(())
    );
}
