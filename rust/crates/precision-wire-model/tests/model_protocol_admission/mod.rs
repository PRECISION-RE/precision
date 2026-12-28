use std::cell::Cell;
use std::error::Error;
use std::ops::ControlFlow;

use precision_fixtures::model_projection::{
    project_buffered_model_source, project_model_acquired_source, project_model_source,
    project_model_staged_source,
};
use precision_wire_model as wire_model;
use precision_wire_model::{
    Buffered, BufferedSource, ModelProjectionError, ModelVisitor, Projection, ScratchRefusal,
    SourceContext, SourceNode, acquire_source, stage_source,
};

#[path = "../support/numeric_source.rs"]
mod numeric_source;
#[path = "../support/prepared_integer.rs"]
mod prepared_integer;

fn assert_original_refusal<Domain: Error + 'static>(
    operation: impl FnOnce(
        &SourceContext<'_>,
        &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Domain>>,
) {
    let account = precision_fixtures::SourceScratchAccount::new(32);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(32, 1).unwrap();
    let mut calls = 0;
    let outcome = operation(&context, &mut |_| {
        calls += 1;
        ControlFlow::Continue(())
    });
    assert!(
        matches!(outcome, Err(ModelProjectionError::Scratch(ScratchRefusal))),
        "unadmitted model protocol reached conversion: {outcome:?}"
    );
    assert_eq!(calls, 0);
    assert_eq!(account.retained(), 32);
    let (retained, requested) = account.refusal().unwrap();
    assert_eq!(retained, 32);
    assert!(requested > 0);
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

fn acquired_projection<Domain: Error + 'static>(
    consumer: &mut ModelVisitor<'_>,
    operation: &mut impl FnMut(
        BufferedSource<'_>,
        &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Domain>>,
) -> Result<Projection, ModelProjectionError<Domain>> {
    let provider_calls = Cell::new(0);
    let source = numeric_source::Source::new(&provider_calls, "7");
    let mut projected = None;
    let acquired = acquire_source(&source, &mut |acquired| {
        projected = Some(operation(acquired, consumer));
        ControlFlow::Continue(())
    });
    assert!(
        matches!(
            acquired,
            Ok(Projection::Completed)
                | Err(precision_wire_model::BufferedSourceError::Scratch(
                    ScratchRefusal
                ))
        ),
        "{acquired:?}"
    );
    assert_eq!(provider_calls.get(), 1);
    projected.unwrap()
}

#[test]
fn direct_model_protocol_refuses_before_consumer_effects() {
    assert_original_refusal(|context, consumer| {
        project_model_source::<u8>(context, SourceNode::Number("7"), consumer)
    });
}

#[test]
fn staged_model_protocol_refuses_before_consumer_effects() {
    assert_original_refusal(|context, consumer| {
        let provider_calls = Cell::new(0);
        let source = numeric_source::Source::new(&provider_calls, "7");
        let mut projected = None;
        let staged = stage_source(&source, &mut |prepared| {
            projected = Some(project_model_staged_source::<
                prepared_integer::PreparedInteger,
            >(context, prepared, consumer));
            ControlFlow::Continue(())
        });
        assert!(
            matches!(
                staged,
                Ok(Projection::Completed)
                    | Err(precision_wire_model::ProjectionError::Scratch(
                        ScratchRefusal
                    ))
            ),
            "{staged:?}"
        );
        assert_eq!(provider_calls.get(), 1);
        projected.unwrap()
    });
}

#[test]
fn acquired_model_protocol_refuses_before_consumer_effects() {
    assert_original_refusal(|context, consumer| {
        acquired_projection(consumer, &mut |source, consumer| {
            project_model_acquired_source::<Buffered<u8>>(context, source, consumer)
        })
    });
}

#[test]
fn static_buffered_model_protocol_refuses_before_consumer_effects() {
    assert_original_refusal(|context, consumer| {
        acquired_projection(consumer, &mut |source, consumer| {
            project_buffered_model_source::<u8>(context, source, consumer)
        })
    });
}
