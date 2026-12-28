//! Complete decoder comparison ownership through Operations and the Connect projection.

use std::sync::Arc;

use connectrpc::ErrorCode;
use precision_api::AnalysisMapping;
use precision_binary_model::InputIdentity;
use precision_clock::{Clock, ManualClock};
use precision_contract::precision::analysis::v1 as wire;
use precision_contract::precision::analysis::v1::__buffa::oneof::decoder_verdict;
use precision_disassembly::{Disagreement, ExplanationClass};
use precision_operations::{DecoderComparisonResult, OperationError, OperationsConfig};
use precision_pass_host::{COLLECTION_OVERHEAD_BYTES, PassFailureKind, PassStop};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::support::{Harness, code_of, human};

fn comparison_image(harness: &Harness) -> InputIdentity {
    let mut bytes = precision_fixtures::small_image();
    // The backed code section contains 256 two-byte conditional jumps.
    for instruction in bytes[0x200..].as_chunks_mut::<2>().0 {
        instruction.copy_from_slice(&[0x75, 0x05]);
    }
    let path = harness.directory.root().join("comparison.exe");
    std::fs::write(&path, &bytes).unwrap();
    harness
        .api
        .operations()
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    InputIdentity::of_content(&bytes)
}

fn request(input: InputIdentity) -> wire::SectionRequest {
    wire::SectionRequest {
        input: input.to_string(),
        section: ".text".to_owned(),
        ..wire::SectionRequest::default()
    }
}

fn domain_storage() -> u64 {
    // Each jump retains one record, its two bytes and both three-byte spellings.
    let disagreement = size_of::<Disagreement>() + COLLECTION_OVERHEAD_BYTES + 2 + 3 + 3;
    (256 * disagreement
        + size_of::<DecoderComparisonResult>()
        + "iced-x86".len()
        + "yaxpeax-x86".len()) as u64
}

fn complete_storage() -> u64 {
    // Domain and wire representations coexist until the projection returns.
    let wire_disagreement = size_of::<wire::Disagreement>()
        + COLLECTION_OVERHEAD_BYTES
        + 2
        + 2 * size_of::<wire::DecoderVerdict>()
        + 2 * size_of::<wire::DecodedInstruction>()
        + 3
        + 3;
    let wire_counts = 2 * (size_of::<wire::ExplanationCount>() + COLLECTION_OVERHEAD_BYTES);
    domain_storage()
        + (size_of::<wire::CompareDecodersResponse>()
            + "iced-x86".len()
            + "yaxpeax-x86".len()
            + 256 * wire_disagreement
            + wire_counts) as u64
}

fn bounded(memory: u64) -> Harness {
    Harness::with_config(
        OperationsConfig::builder()
            .bounds(
                ResourceBounds::builder()
                    .pass_memory_bytes(memory)
                    .entry_count(256)
                    .build(),
            )
            .build(),
    )
}

fn assert_complete(response: &wire::CompareDecodersResponse) {
    assert_eq!(response.primary_decoder, "iced-x86");
    assert_eq!(response.secondary_decoder, "yaxpeax-x86");
    assert_eq!(response.positions, 256);
    assert_eq!(response.disagreements.len(), 256);
    for (index, disagreement) in response.disagreements.iter().enumerate() {
        assert_eq!(
            disagreement.address,
            precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + index as u64 * 2
        );
        assert_eq!(disagreement.instruction_bytes, [0x75, 0x05]);
        for (verdict, spelling) in [
            (&disagreement.primary, "jne"),
            (&disagreement.secondary, "jnz"),
        ] {
            let Some(decoder_verdict::Outcome::Decoded(instruction)) = &verdict.outcome else {
                panic!("the conditional jump must decode");
            };
            assert_eq!(instruction.length, 2);
            assert_eq!(instruction.mnemonic, spelling);
        }
        assert_eq!(
            disagreement.explanation.as_known(),
            Some(wire::ExplanationClass::EXPLANATION_CLASS_CONDITION_CODE_SYNONYM)
        );
    }
    assert_eq!(response.counts.len(), 2);
    assert_eq!(
        response.counts[0].explanation.as_known(),
        Some(wire::ExplanationClass::EXPLANATION_CLASS_UNSPECIFIED)
    );
    assert_eq!(response.counts[0].count, 0);
    assert_eq!(
        response.counts[1].explanation.as_known(),
        Some(wire::ExplanationClass::EXPLANATION_CLASS_CONDITION_CODE_SYNONYM)
    );
    assert_eq!(response.counts[1].count, 256);
}

#[tokio::test]
async fn complete_wire_scope_has_independent_exact_one_over_and_lifted_bounds() {
    for (memory, accepted) in [
        (complete_storage(), true),
        (complete_storage() - 1, false),
        (complete_storage() * 2, true),
    ] {
        let harness = bounded(memory);
        let input = comparison_image(&harness);
        let sequence = harness
            .api
            .operations()
            .project()
            .journal()
            .last_sequence()
            .unwrap();
        let response = harness
            .analysis(&human("cli", "alice"))
            .compare_decoders(request(input))
            .await;
        if accepted {
            assert_complete(&response.unwrap().into_owned());
        } else {
            assert_eq!(code_of(response), ErrorCode::ResourceExhausted);
        }
        let direct = harness
            .api
            .operations()
            .compare_decoders(input, ".text")
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        assert_eq!(direct.report().disagreements().len(), 256);
        assert_eq!(
            direct
                .report()
                .explained_by_class()
                .get(&ExplanationClass::ConditionCodeSynonym),
            Some(&256)
        );
        assert_eq!(
            harness
                .api
                .operations()
                .project()
                .journal()
                .last_sequence()
                .unwrap(),
            sequence
        );
    }
}

#[test]
fn domain_names_and_projection_share_the_same_memory_scope() {
    for (memory, accepted) in [(domain_storage(), true), (domain_storage() - 1, false)] {
        let harness = bounded(memory);
        let input = comparison_image(&harness);
        let direct = harness.api.operations().compare_decoders(input, ".text");
        assert_eq!(direct.is_ok(), accepted);
        let wire = harness.api.operations().compare_decoders_with(
            input,
            ".text",
            AnalysisMapping::comparison,
        );
        assert!(
            matches!(wire, Err(OperationError::Pass(failure)) if matches!(failure.kind(), PassFailureKind::Stopped(PassStop::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, .. }))))
        );
        assert!(harness.api.operations().image(input).is_ok());
    }
}

#[test]
fn retained_operation_overflow_preserves_the_typed_accounting_cause() {
    let harness = bounded(u64::MAX);
    let input = comparison_image(&harness);
    let refusal = harness
        .api
        .operations()
        .compare_decoders_with(input, ".text", |_, budget| {
            budget.charge_payload(usize::MAX)?;
            Ok(())
        })
        .unwrap_err();
    assert!(
        matches!(refusal, OperationError::Pass(failure) if matches!(failure.kind(), PassFailureKind::Stopped(PassStop::Bound(ResourceBoundError::AccountingOverflow { bound: ResourceBound::PassMemory, .. }))))
    );
    assert!(
        harness
            .api
            .operations()
            .compare_decoders(input, ".text")
            .is_ok()
    );
}

#[test]
fn projection_exhaustion_refuses_publication_before_a_later_healthy_operation() {
    let harness = Harness::new();
    let input = comparison_image(&harness);
    let clock = Arc::new(ManualClock::new());
    let bounds = ResourceBounds::builder().pass_time_budget_ms(100).build();
    let harness = harness.reopened_with_config_on(
        OperationsConfig::builder().bounds(bounds).build(),
        Arc::clone(&clock) as Arc<dyn Clock>,
    );
    let mut entered = false;
    let refusal = harness
        .api
        .operations()
        .compare_decoders_with(input, ".text", |_, budget| -> Result<(), PassStop> {
            entered = true;
            clock.advance(bounds.pass_time_budget());
            budget.checkpoint()?;
            Ok(())
        })
        .unwrap_err();
    assert!(entered);
    assert!(
        matches!(refusal, OperationError::Pass(failure) if matches!(failure.kind(), PassFailureKind::BudgetExceeded { .. }))
    );
    let healthy = harness.api.operations().compare_decoders(input, ".text");
    assert!(healthy.is_ok(), "healthy comparison refused: {healthy:?}");
}
