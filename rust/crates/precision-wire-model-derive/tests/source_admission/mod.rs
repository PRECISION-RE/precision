mod input;

use std::cell::Cell;
use std::error::Error;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use precision_wire_model::{
    BufferedSourceModel, LocalScratchPreparation, ModelOperation, ModelVisitor, Projection,
    ScratchGrant, ScratchRefusal, SourceContext, SourceModel, SourceNode, SourceOccurrence,
    SourceValue, TypedFailureCapture, WireNode, WireValue, acquire_source,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use input::Input;
use precision_fixtures::SourceScratchAccount;

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = RecordView)]
#[wire_source(error = RecordError, buffered_error = BufferedRecordError)]
struct Record<T> {
    value: T,
}

fn with_record<T: SourceModel>(
    context: &SourceContext<'_>,
    input: &Input,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, T::Error> {
    let mut outcome = None;
    let _ = input.visit_source_root(&mut |source| {
        outcome = Some(T::with_source(
            &precision_wire_model::ModelOperation::raw(context),
            source,
            visitor,
        ));
        ControlFlow::Break(())
    });
    outcome.unwrap()
}

/// State of the direct path between its walk and its delivery: the source node and the validation hook.
const DIRECT_HANDOFF: usize =
    size_of::<SourceNode<'static>>() + size_of::<Option<&mut dyn FnMut() -> ControlFlow<()>>>();

/// State of the acquired path between its walk and its delivery: the source node.
const ACQUIRED_HANDOFF: usize = size_of::<SourceNode<'static>>();

/// Bytes the account holds while `value`, a view of one member, is delivered.
///
/// The sum of the two admissions of a delivery: the construction frame, under which the member is read, then the
/// view frame. A charge above this sum is seen, and so is a charge below it.
fn delivery_bytes<Error: std::error::Error + 'static>(
    value: &dyn WireValue,
    handoff: usize,
) -> u64 {
    // The conversions of the walk hand one reply on at a time: the largest is charged.
    let reply = size_of::<Result<Projection, Error>>()
        .max(size_of::<Result<ControlFlow<(), Projection>, Error>>())
        .max(size_of::<
            Result<ControlFlow<(), ControlFlow<(), Projection>>, Error>,
        >());
    let construction = reply
        + size_of::<[Option<SourceOccurrence<'_>>; 1]>()
        + size_of::<Option<TypedFailureCapture>>()
        + size_of::<&SourceContext<'_>>()
        + size_of::<&mut ModelVisitor<'_>>()
        + size_of::<&ModelOperation<'_, '_, '_, Error>>()
        + handoff
        + size_of::<LocalScratchPreparation<'_>>();
    let view = size_of_val(value)
        + size_of::<&SourceContext<'_>>()
        + size_of::<&TypedFailureCapture>()
        + size_of::<&[Option<SourceOccurrence<'_>>; 1]>()
        + size_of::<&mut ModelVisitor<'_>>()
        + size_of::<Result<Projection, Error>>()
        + size_of::<ControlFlow<()>>();
    (construction + view) as u64
}

fn with_buffered_record<T: BufferedSourceModel>(
    context: &SourceContext<'_>,
    input: &Input,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, T::Error> {
    let mut outcome = None;
    let acquired = acquire_source(input, &mut |source| {
        outcome = Some(T::with_buffered_source(
            &precision_wire_model::ModelOperation::raw(context),
            source,
            visitor,
        ));
        ControlFlow::Break(())
    });
    let outcome = outcome.expect("the source reaches the model");
    // A refusal of the model also ends the acquisition; the model states it with its cause.
    if outcome.is_ok() {
        acquired.unwrap();
    }
    outcome
}

/// Refusals one byte below the first admission of one delivery, and one byte below the peak of the delivery.
fn assert_view_admissions<Failure: Error + 'static>(
    deliver: impl Fn(&SourceContext<'_>, &Input, &mut ModelVisitor<'_>) -> Result<Projection, Failure>,
) {
    let attempt = |limit: u64| {
        let account = SourceScratchAccount::new(limit);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let input = Input::builder().build();
        let mut consumed = false;
        let outcome = deliver(&context, &input, &mut |_| {
            consumed = true;
            ControlFlow::Continue(())
        });
        assert_eq!(account.retained(), 32);
        let refusal = account.refusal();
        drop(sibling);
        assert_eq!(account.retained(), 0);
        (outcome, refusal, input.members(), consumed)
    };
    let (_, refusal, _, _) = attempt(32);
    let (_, first_admission) = refusal.expect("the sibling alone leaves no room for a view");
    let required = SourceScratchAccount::smallest_limit(32, |account| {
        let context = SourceContext::charged(account);
        let Ok(_sibling) = context.reserve(1, 32) else {
            return;
        };
        let _ = deliver(&context, &Input::builder().build(), &mut |_| {
            ControlFlow::Continue(())
        });
    });
    // Members are read under the first admission and after it: the peak lies above it.
    assert!(required > 32 + first_admission);

    let (outcome, refusal, members, consumed) = attempt(32 + first_admission - 1);
    assert!(
        outcome
            .unwrap_err()
            .source()
            .unwrap()
            .is::<ScratchRefusal>()
    );
    assert_eq!(refusal, Some((32, first_admission)));
    assert_eq!(members, 0);
    assert!(!consumed);

    let (outcome, refusal, members, consumed) = attempt(required - 1);
    let failure = outcome.unwrap_err();
    let mut causes = std::iter::successors(failure.source(), |&cause| cause.source());
    assert!(causes.any(<dyn Error>::is::<ScratchRefusal>));
    let (held, requested) = refusal.expect("one byte is missing");
    assert_eq!(held + requested, required);
    assert!(members > 0);
    assert!(!consumed);
}

#[test]
fn direct_and_acquired_positional_views_preserve_the_declared_output() {
    let account = SourceScratchAccount::new(u64::MAX);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 32).unwrap();
    let expected = serde_json::to_value(Record { value: true }).unwrap();
    // A keyed record and a positional one hold the same bytes on each path.
    for positional in [false, true] {
        let input = Input::builder().positional(positional).build();
        let buffered = Cell::new(false);
        let mut consume = |value: &dyn WireValue| {
            let bytes = if buffered.get() {
                delivery_bytes::<<Record<bool> as BufferedSourceModel>::Error>(
                    value,
                    ACQUIRED_HANDOFF,
                )
            } else {
                delivery_bytes::<<Record<bool> as SourceModel>::Error>(value, DIRECT_HANDOFF)
            };
            assert_eq!(account.retained(), 32 + bytes);
            assert_eq!(precision_fixtures::finite_json(value), expected);
            ControlFlow::Continue(())
        };
        with_record::<Record<bool>>(&context, &input, &mut consume).unwrap();
        assert_eq!(account.retained(), 32);
        buffered.set(true);
        with_buffered_record::<Record<bool>>(&context, &input, &mut consume).unwrap();
        assert_eq!(account.retained(), 32);
    }
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

#[test]
fn acquired_view_refuses_before_members_and_releases_after_consumer_unwind() {
    let account = SourceScratchAccount::new(u64::MAX);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 32).unwrap();
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        let _ = with_buffered_record::<Record<bool>>(
            &context,
            &Input::builder().build(),
            &mut |value| {
                let bytes = delivery_bytes::<<Record<bool> as BufferedSourceModel>::Error>(
                    value,
                    ACQUIRED_HANDOFF,
                );
                assert_eq!(account.retained(), 32 + bytes);
                panic!("acquired consumer unwind")
            },
        );
    }));
    assert_eq!(
        panicked.unwrap_err().downcast_ref::<&str>(),
        Some(&"acquired consumer unwind")
    );
    assert_eq!(account.retained(), 32);
    drop(sibling);
    assert_eq!(account.retained(), 0);

    assert_view_admissions(with_buffered_record::<Record<bool>>);
}

#[test]
fn generated_view_remains_charged_through_completion_stop_and_unwind() {
    let account = SourceScratchAccount::new(u64::MAX);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 32).unwrap();
    let expected = |value: &dyn WireValue| {
        32 + delivery_bytes::<<Record<bool> as SourceModel>::Error>(value, DIRECT_HANDOFF)
    };
    for control in [ControlFlow::Continue(()), ControlFlow::Break(())] {
        let projection =
            with_record::<Record<bool>>(&context, &Input::builder().build(), &mut |value| {
                assert_eq!(account.retained(), expected(value));
                control
            })
            .unwrap();
        assert_eq!(projection, Projection::from(control));
        assert_eq!(account.retained(), 32);
    }
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        let _ = with_record::<Record<bool>>(&context, &Input::builder().build(), &mut |value| {
            assert_eq!(account.retained(), expected(value));
            panic!("consumer unwind")
        });
    }));
    assert_eq!(
        panicked.unwrap_err().downcast_ref::<&str>(),
        Some(&"consumer unwind")
    );
    assert_eq!(account.retained(), 32);
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

#[test]
fn one_byte_below_a_record_admission_refuses_before_its_effects_on_original_account() {
    assert_view_admissions(with_record::<Record<bool>>);
}

#[test]
fn nested_generated_views_overlap_on_the_same_account_during_replay() {
    let account = SourceScratchAccount::new(u64::MAX);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 32).unwrap();
    let mut outer_alone = 0;
    with_record::<Record<Record<bool>>>(
        &context,
        &Input::builder().nested(true).build(),
        &mut |outer| {
            outer_alone = account.retained() - 32;
            let bytes = delivery_bytes::<<Record<Record<bool>> as SourceModel>::Error>(
                outer,
                DIRECT_HANDOFF,
            );
            assert_eq!(outer_alone, bytes);
            ControlFlow::Continue(())
        },
    )
    .unwrap();
    assert_eq!(account.retained(), 32);
    let mut nested = false;
    with_record::<Record<Record<bool>>>(
        &context,
        &Input::builder().nested(true).build(),
        &mut |outer| {
            assert_eq!(account.retained(), 32 + outer_alone);
            let visited = outer.visit_root(&mut |node| {
                let WireNode::Object(object) = node else {
                    panic!("named outer view")
                };
                object.visit_members(&mut |_, node| {
                    let WireNode::Object(child) = node else {
                        panic!("named nested view")
                    };
                    // The child is held on top of the outer view, beside the walk that replays it.
                    let child_bytes = (size_of_val(child)
                        + size_of::<ScratchGrant<'_>>()
                        + size_of::<precision_wire_model::TypedFailureCapture>()
                        + size_of::<
                            Result<
                                Projection,
                                precision_wire_model::TypedFailureBoundaryError<
                                    <Record<bool> as SourceModel>::Error,
                                >,
                            >,
                        >()) as u64;
                    assert!(account.retained() >= 32 + outer_alone + child_bytes);
                    nested = true;
                    ControlFlow::Continue(())
                })
            });
            assert_eq!(account.retained(), 32 + outer_alone);
            visited
        },
    )
    .unwrap();
    assert!(nested);
    assert_eq!(account.retained(), 32);
    drop(sibling);
    assert_eq!(account.retained(), 0);
}

#[test]
fn original_provider_stop_releases_view_without_consuming_an_incomplete_record() {
    let account = SourceScratchAccount::new(u64::MAX);
    let context = SourceContext::charged(&account);
    let sibling = context.reserve(1, 32).unwrap();
    let mut consumed = false;
    let input = Input::builder().stop(true).build();
    let failure = with_record::<Record<bool>>(&context, &input, &mut |_| {
        consumed = true;
        ControlFlow::Continue(())
    })
    .unwrap_err();
    assert!(matches!(
        failure,
        precision_wire_model::ObjectModelError::Members(
            precision_wire_model::CollectionSourceError::Producer(
                precision_wire_model::ProjectionError::ProducerStopped
            )
        )
    ));
    assert_eq!(input.members(), 1);
    assert!(!consumed);
    assert_eq!(account.retained(), 32);
    drop(sibling);
    assert_eq!(account.retained(), 0);
}
