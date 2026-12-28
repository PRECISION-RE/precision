//! Streamed set assertions: the canonical record projects the owned assertion's record; each rule refuses its cause.

#![forbid(unsafe_code)]
#![expect(
    clippy::unwrap_used,
    reason = "the fixture values are valid by construction"
)]

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::error::Error;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use precision_binary_model::{StageAddress, VirtualAddress};
use precision_claims::{SetAssertion, SetExtent};
use precision_project_format::{
    ByteSink, CountSink, EmissionMode, ModelSourceError, SourceDocument, emit_scoped, encode_record,
};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    CanonicalSequenceError, CollectionSourceError, Projection, SourceConstruction, SourceModel,
    SourceShape, SourceShapeError,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[path = "support/pass_memory.rs"]
mod pass_memory;

/// A set held by a non-constructed declaration: an unbounded set is streamed, not constructed.
#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
#[wire(view = TargetedView)]
#[wire_source(error = TargetedError, buffered_error = TargetedBufferedError)]
struct Targeted {
    targets: SetAssertion<StageAddress>,
}

/// Projects the source of `text` as `Declared` and returns its canonical record emission.
fn projected_record<Declared: SourceModel>(text: &[u8]) -> Result<Vec<u8>, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(text, &memory).map_err(|error| format!("{error:?}"))?;
    let mut emitted = Vec::new();
    let outcome = document.with_model::<Declared, Infallible>(&mut |value| {
        let mut output = ByteSink::default();
        emit_scoped(value, EmissionMode::Record, &mut output).unwrap();
        emitted = output.into_bytes();
        Ok(ControlFlow::Continue(()))
    });
    assert_eq!(memory.retained_bytes(), 0);
    match outcome {
        Ok(Projection::Completed) => Ok(emitted),
        Ok(Projection::Stopped) => Err("projection stopped".to_owned()),
        Err(error) => Err(format!("{error:?}")),
    }
}

fn target(address: u64) -> StageAddress {
    StageAddress::RuntimeImage(VirtualAddress::new(address))
}

#[test]
fn a_canonical_closed_set_projects_the_record_of_the_owned_assertion() {
    let value = Targeted {
        targets: SetAssertion::builder()
            .members(BTreeSet::from([target(4096), target(8192)]))
            .extent(SetExtent::Closed)
            .build(),
    };
    let text = serde_json::to_string(&value).unwrap();
    assert_eq!(
        projected_record::<Targeted>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn the_extent_before_the_members_projects_the_same_canonical_record() {
    let value = Targeted {
        targets: SetAssertion::builder()
            .members(BTreeSet::from([target(4096)]))
            .extent(SetExtent::Open)
            .build(),
    };
    let members = serde_json::to_string(value.targets.members()).unwrap();
    let text = format!(r#"{{"targets":{{"extent":"open","members":{members}}}}}"#);
    assert_eq!(
        projected_record::<Targeted>(text.as_bytes()),
        Ok(encode_record(&value).unwrap())
    );
}

#[test]
fn each_set_rule_is_refused_by_its_cause() {
    let (low, high) = (
        serde_json::to_string(&target(4096)).unwrap(),
        serde_json::to_string(&target(8192)).unwrap(),
    );
    let refusals = [
        (
            format!(r#"{{"targets":{{"members":[{high},{low}],"extent":"open"}}}}"#),
            "NotCanonical",
        ),
        (
            format!(r#"{{"targets":{{"members":[{low},{low}],"extent":"open"}}}}"#),
            "NotCanonical",
        ),
        (
            format!(r#"{{"targets":{{"members":[{low}],"extent":"open","extra":true}}}}"#),
            "Unknown",
        ),
        (format!(r#"{{"targets":{{"members":[{low}]}}}}"#), "Missing"),
    ];
    for (text, cause) in refusals {
        let refusal = projected_record::<Targeted>(text.as_bytes()).unwrap_err();
        assert!(
            refusal.contains(cause),
            "{cause} is refused, got {refusal} for {text}"
        );
    }
}

/// Projects the set record in `bytes` once and counts its emission, when the ceiling admits both.
fn counts_set(bytes: &[u8], memory: &ScopedMemory<'_, ResourceBounds>) -> bool {
    let Ok(document) = SourceDocument::parse(bytes, memory) else {
        return false;
    };
    let mut counted = None;
    let mut calls = 0;
    let outcome = document.with_model::<SetAssertion<StageAddress>, Infallible>(&mut |value| {
        calls += 1;
        assert_eq!(calls, 1, "the consumer is called once");
        let mut output = CountSink::default();
        // A ceiling too low for the emission stops it, which leaves the record uncounted.
        if emit_scoped(value, EmissionMode::Record, &mut output).is_ok() {
            counted = Some(output.count());
        }
        Ok(ControlFlow::Continue(()))
    });
    matches!(outcome, Ok(Projection::Completed)) && counted == Some(bytes.len() as u64)
}

#[test]
fn a_large_canonical_target_set_projects_without_retaining_its_members() {
    let record = |members: u64| {
        let assertion = SetAssertion::builder()
            .members((0..members).map(target).collect::<BTreeSet<_>>())
            .extent(SetExtent::Closed)
            .build();
        encode_record(&assertion).unwrap()
    };
    // The ceiling is what two members need: a projection that retained its members would need more for more.
    let short = record(2);
    let ceiling = pass_memory::least_pass_memory(|bounds| {
        let memory = ScopedMemory::new(bounds);
        memory
            .reserve(32)
            .is_ok_and(|_sibling| counts_set(&short, &memory))
    });
    let bytes = record(4096);
    let bounds = ResourceBounds::builder().pass_memory_bytes(ceiling).build();
    assert!(bytes.len() as u64 > ceiling);
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut projected = false;
    let allocations = allocation_counter::measure(|| {
        projected = counts_set(&bytes, &memory);
    });
    assert!(projected, "4096 members project under the ceiling of two");
    assert!(allocations.bytes_max <= ceiling - 32, "{allocations:?}");
    assert_eq!(memory.retained_bytes(), 32);
    eprintln!(
        "set_source_bytes={} heap_peak_bytes={}",
        bytes.len(),
        allocations.bytes_max
    );
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn member_validation_and_required_fields_precede_the_first_order_failure() {
    type SetSourceError = <SetAssertion<StageAddress> as SourceModel>::Error;

    let low = serde_json::to_string(&target(4096)).unwrap();
    let high = serde_json::to_string(&target(8192)).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    for members in [format!("{high},{low}"), format!("{low},{low}")] {
        let bytes = format!(r#"{{"members":[{members}],"extent":"open"}}"#);
        let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
        let refusal = document
            .with_model::<SetAssertion<StageAddress>, Infallible>(&mut |_| {
                panic!("invalid member order reached the visitor")
            })
            .unwrap_err();
        assert!(matches!(
            refusal,
            ModelSourceError::Domain {
                source: SetSourceError::NotCanonical(CanonicalSequenceError::NotCanonical {
                    position: 1
                })
            }
        ));
        assert_eq!(memory.retained_bytes(), 32);
    }
    let bytes = format!(r#"{{"members":[{high},{low}]}}"#);
    let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
    assert!(matches!(
        document.with_model::<SetAssertion<StageAddress>, Infallible>(&mut |_| {
            panic!("missing extent reached the visitor")
        }),
        Err(ModelSourceError::Domain {
            source: SetSourceError::Missing { member: "extent" }
        })
    ));
    let bytes = format!(
        r#"{{"members":[{high},{low},{{"stage":"runtime_image","address":18446744073709551616}}],"extent":"open"}}"#
    );
    let document = SourceDocument::parse(bytes.as_bytes(), &memory).unwrap();
    let refusal = document
        .with_model::<SetAssertion<StageAddress>, Infallible>(&mut |_| {
            panic!("invalid final member reached the visitor")
        })
        .unwrap_err();
    eprintln!("late_member_refusal={refusal:?}");
    let mut cause: &dyn Error = &refusal;
    let mut final_member = false;
    loop {
        if let Some(CollectionSourceError::Element { index, .. }) =
            cause.downcast_ref::<CollectionSourceError<<StageAddress as SourceModel>::Error>>()
        {
            assert_eq!(*index, 2);
            final_member = true;
        }
        if let Some(source) = cause.downcast_ref::<SourceShapeError>() {
            assert_eq!(
                *source,
                SourceShapeError::Mismatch {
                    expected: SourceShape::Text,
                    found: SourceShape::Number,
                }
            );
            break;
        }
        cause = cause.source().expect("the original shape cause survives");
    }
    assert!(final_member);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[cfg(test)]
#[path = "support/owned_capacity.rs"]
mod owned_capacity;

#[test]
fn target_claims_keep_the_final_member_allocation_for_the_entire_visit() {
    use precision_claims::FactValue;
    use precision_wire_model::Buffered;

    // Five entries force a growth from four to eight while the old grant is still live.
    let request = (8, size_of::<StageAddress>() as u64);
    for extent in [SetExtent::Open, SetExtent::Closed] {
        let targets = SetAssertion::builder()
            .members((0..5).map(target).collect())
            .extent(extent)
            .build();
        let text = serde_json::to_string(&targets).unwrap();
        owned_capacity::check_owned_capacity::<SetAssertion<StageAddress>>(&text, request);
        owned_capacity::check_owned_capacity::<Buffered<SetAssertion<StageAddress>>>(
            &text, request,
        );
        for value in [
            FactValue::CallTargets {
                targets: targets.clone(),
            },
            FactValue::SwitchTargets { targets },
        ] {
            let text = serde_json::to_string(&value).unwrap();
            owned_capacity::check_owned_capacity::<FactValue>(&text, request);
            owned_capacity::check_owned_capacity::<Buffered<FactValue>>(&text, request);
        }
    }
}

#[test]
fn construction_checks_member_order_after_validating_the_full_declaration() {
    type Targets = SetAssertion<StageAddress>;
    type Failure = <Targets as SourceModel>::Error;

    let low = serde_json::to_string(&target(10)).unwrap();
    let high = serde_json::to_string(&target(20)).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(31).unwrap();
    let refused = |text: String| {
        let doc = SourceDocument::parse(text.as_bytes(), &memory).unwrap();
        let mut failure = None;
        let result = doc
            .project(&mut |context, node| {
                let operation = precision_wire_model::ModelOperation::raw(context);
                failure = Some(Targets::construct_direct(&operation, node).unwrap_err());
                ControlFlow::Continue(())
            })
            .unwrap();
        assert_eq!(result, Projection::Completed);
        assert_eq!(memory.retained_bytes(), 31);
        failure.unwrap()
    };

    for members in [format!("{high},{low}"), format!("{low},{low}")] {
        assert!(matches!(
            refused(format!(r#"{{"members":[{members}],"extent":"open"}}"#)),
            Failure::NotCanonical(CanonicalSequenceError::NotCanonical { position: 1 })
        ));
        assert!(matches!(
            refused(format!(r#"{{"members":[{members}]}}"#)),
            Failure::Missing { member: "extent" }
        ));
        assert!(matches!(
            refused(format!(r#"{{"members":[{members},null],"extent":"open"}}"#)),
            Failure::Members(_)
        ));
    }
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn source_stop_and_unwind_release_the_original_workspace() {
    let assertion = SetAssertion::builder()
        .members(BTreeSet::from([target(4096), target(8192)]))
        .extent(SetExtent::Closed)
        .build();
    let bytes = encode_record(&assertion).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(&bytes, &memory).unwrap();
    let mut calls = 0;
    let outcome = document.with_model::<SetAssertion<StageAddress>, Infallible>(&mut |_| {
        calls += 1;
        Ok(ControlFlow::Break(()))
    });
    assert_eq!(outcome.unwrap(), Projection::Stopped);
    assert_eq!(calls, 1);
    assert_eq!(memory.retained_bytes(), 32);
    let unwind = catch_unwind(AssertUnwindSafe(|| {
        let _ = document.with_model::<SetAssertion<StageAddress>, Infallible>(&mut |_| {
            panic!("set source visitor unwind")
        });
    }));
    assert!(unwind.is_err());
    assert_eq!(memory.retained_bytes(), 32);
    let mut constructed = None;
    let outcome = document.project(&mut |context, node| {
        let ControlFlow::Continue(assertion) = SetAssertion::<StageAddress>::construct_direct(
            &precision_wire_model::ModelOperation::raw(context),
            node,
        )
        .unwrap() else {
            return ControlFlow::Break(());
        };
        constructed = Some(assertion);
        ControlFlow::Continue(())
    });
    assert_eq!(outcome.unwrap(), Projection::Completed);
    assert_eq!(constructed.unwrap(), assertion);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
