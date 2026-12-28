//! The sweep and the comparison as passes of the pass host: they stop at their budget and at their bounds, and a
//! decoder that panics fails the pass alone.

use std::sync::Arc;

use precision_decoder::{DecodeError, Decoder};
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_disassembly::{
    DecoderComparisonPass, Disagreement, LINEAR_DISASSEMBLY_PASS_NAME, LinearDisassembly,
    SemanticToken, SweepEntry,
};
use precision_pass_host::{
    COLLECTION_OVERHEAD_BYTES, MemoryInFlightRecord, PassFailureKind, PassHost, PassIdentity,
    PassSelection, PassStop, PassTrigger,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::support::{ScriptedDecoder, base};

/// More entries than the interval at which a pass observes its deadline.
const MANY_NOPS: usize = 8192;

fn host(bounds: ResourceBounds) -> PassHost {
    PassHost::builder()
        .bounds(bounds)
        .selection(PassSelection::normal())
        .record(Arc::new(MemoryInFlightRecord::new()))
        .build()
}

fn identity() -> PassIdentity {
    PassIdentity::built_in(LINEAR_DISASSEMBLY_PASS_NAME).unwrap()
}

#[test]
fn hosted_linear_retention_includes_the_complete_document_and_nested_mnemonic() {
    use std::error::Error;

    let bytes = [0x90];
    let pass = LinearDisassembly::builder()
        .identity(identity())
        .decoder(&IcedDecoder)
        .bytes(&bytes)
        .start(base())
        .build()
        .unwrap();
    let document_bytes = size_of::<String>()
        + 8
        + size_of::<SemanticToken>() * 2
        + 13
        + 13
        + size_of::<[u32; 5]>() * 2;
    let exact =
        u64::try_from(size_of::<SweepEntry>() + COLLECTION_OVERHEAD_BYTES + 3 + document_bytes)
            .unwrap();
    let record_only =
        u64::try_from(size_of::<SweepEntry>() + COLLECTION_OVERHEAD_BYTES + 3).unwrap();
    for limit in [0, record_only, exact - 1, exact, exact + 1] {
        let host = host(ResourceBounds::builder().pass_memory_bytes(limit).build());
        match host.run(&pass, PassTrigger::Requested) {
            Ok(std::ops::ControlFlow::Continue(report)) => {
                assert!(limit >= exact);
                assert_eq!(report.output().document().text(), "00401000  nop");
                assert_eq!(report.output().document().relative_tokens().len(), 10);
            }
            Ok(std::ops::ControlFlow::Break(())) => panic!("pass stopped"),
            Err(failure) => {
                assert!(limit < exact);
                let kind = failure
                    .source()
                    .unwrap()
                    .downcast_ref::<PassFailureKind>()
                    .unwrap();
                let stop = kind.source().unwrap().downcast_ref::<PassStop>().unwrap();
                let bound = stop
                    .source()
                    .unwrap()
                    .downcast_ref::<ResourceBoundError>()
                    .unwrap();
                assert!(
                    matches!(bound, ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: found, attempted } if *found == limit && *attempted > limit)
                );
            }
        }
        let healthy = DecoderComparisonPass::builder()
            .identity(identity())
            .primary(&IcedDecoder)
            .secondary(&IcedDecoder)
            .bytes(&bytes)
            .start(base())
            .build()
            .unwrap();
        assert_eq!(
            host.run(&healthy, PassTrigger::Requested)
                .unwrap()
                .continue_value()
                .expect("pass completed")
                .output()
                .positions(),
            1
        );
    }
}

#[test]
fn real_decoder_disagreement_retention_has_exact_and_liftable_memory_admission() {
    let bytes = [0x75, 0x00];
    let primary = IcedDecoder.decode(&bytes, base()).unwrap();
    let secondary = YaxpeaxDecoder.decode(&bytes, base()).unwrap();
    assert_ne!(primary.mnemonic(), secondary.mnemonic());
    let exact = u64::try_from(
        size_of::<Disagreement>()
            + COLLECTION_OVERHEAD_BYTES
            + bytes.len()
            + primary.mnemonic().as_str().len()
            + secondary.mnemonic().as_str().len(),
    )
    .unwrap();
    let pass = DecoderComparisonPass::builder()
        .identity(identity())
        .primary(&IcedDecoder)
        .secondary(&YaxpeaxDecoder)
        .bytes(&bytes)
        .start(base())
        .build()
        .unwrap();
    for limit in [0, exact - 1, exact, exact + 1] {
        let host = host(ResourceBounds::builder().pass_memory_bytes(limit).build());
        match host.run(&pass, PassTrigger::Requested) {
            Ok(std::ops::ControlFlow::Continue(report)) => {
                assert!(limit >= exact);
                assert_eq!(report.output().disagreements().len(), 1);
                assert_eq!(report.output().disagreements()[0].bytes(), bytes);
            }
            Ok(std::ops::ControlFlow::Break(())) => panic!("pass stopped"),
            Err(failure) => {
                assert!(limit < exact);
                assert!(
                    matches!(failure.kind(), PassFailureKind::Stopped(PassStop::Bound(ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: found, attempted })) if *found == limit && *attempted > limit)
                );
            }
        }
    }
    let repeated = bytes.repeat(2);
    let pass = DecoderComparisonPass::builder()
        .identity(identity())
        .primary(&IcedDecoder)
        .secondary(&YaxpeaxDecoder)
        .bytes(&repeated)
        .start(base())
        .build()
        .unwrap();
    assert!(
        host(ResourceBounds::builder().pass_memory_bytes(exact).build())
            .run(&pass, PassTrigger::Requested)
            .is_err()
    );
    assert_eq!(
        host(
            ResourceBounds::builder()
                .pass_memory_bytes(exact * 2)
                .build()
        )
        .run(&pass, PassTrigger::Requested)
        .unwrap()
        .continue_value()
        .expect("pass completed")
        .output()
        .disagreements()
        .len(),
        2
    );
}

#[test]
fn the_pass_returns_the_sweep_under_its_identity() {
    let bytes = [0x55, 0x8B, 0xEC, 0x5D, 0xC3];
    let pass = LinearDisassembly::builder()
        .identity(identity())
        .decoder(&IcedDecoder)
        .bytes(&bytes)
        .start(base())
        .build()
        .unwrap();

    let report = host(ResourceBounds::default())
        .run(&pass, PassTrigger::Requested)
        .unwrap()
        .continue_value()
        .expect("pass completed");

    assert_eq!(report.identity(), &identity());
    let disassembly = report.output();
    assert_eq!(disassembly.start(), base());
    assert_eq!(disassembly.instruction_count(), 4);
    assert_eq!(disassembly.byte_count(), 5);
}

#[test]
fn the_pass_lists_the_bytes_that_start_no_instruction() {
    let decoder = ScriptedDecoder::named("scripted").instruction(0x90, 1, "nop");
    let pass = LinearDisassembly::builder()
        .identity(identity())
        .decoder(&decoder)
        .bytes(&[0x90, 0xFF, 0x90])
        .start(base())
        .build()
        .unwrap();

    let report = host(ResourceBounds::default())
        .run(&pass, PassTrigger::Requested)
        .unwrap()
        .continue_value()
        .expect("pass completed");

    let entries = report.output().entries();
    assert_eq!(entries.len(), 3);
    assert!(matches!(
        entries[1],
        SweepEntry::Invalid {
            byte: 0xFF,
            error: DecodeError::Invalid,
            ..
        }
    ));
    assert_eq!(report.output().instruction_count(), 2);
}

#[test]
fn a_pass_that_overruns_its_budget_fails_alone_with_its_identity() {
    let bytes = vec![0x90; MANY_NOPS];
    let pass = LinearDisassembly::builder()
        .identity(identity())
        .decoder(&IcedDecoder)
        .bytes(&bytes)
        .start(base())
        .build()
        .unwrap();
    let host = host(ResourceBounds::builder().pass_time_budget_ms(0).build());

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert_eq!(failure.identity(), &identity());
    assert!(
        matches!(failure.kind(), PassFailureKind::BudgetExceeded { .. }),
        "{failure}"
    );
}

#[test]
fn a_pass_that_would_keep_more_entries_than_the_bound_stops_naming_the_bound() {
    let bytes = vec![0x90; 20];
    let pass = LinearDisassembly::builder()
        .identity(identity())
        .decoder(&IcedDecoder)
        .bytes(&bytes)
        .start(base())
        .build()
        .unwrap();
    let host = host(ResourceBounds::builder().entry_count(10).build());

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert!(
        matches!(
            failure.kind(),
            PassFailureKind::Stopped(PassStop::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::EntryCount,
                limit: 10,
                attempted: 11,
            }))
        ),
        "{failure}"
    );
}

#[test]
fn entries_up_to_the_bound_are_kept() {
    let bytes = vec![0x90; 10];
    let pass = LinearDisassembly::builder()
        .identity(identity())
        .decoder(&IcedDecoder)
        .bytes(&bytes)
        .start(base())
        .build()
        .unwrap();
    let host = host(ResourceBounds::builder().entry_count(10).build());

    let report = host
        .run(&pass, PassTrigger::Requested)
        .unwrap()
        .continue_value()
        .expect("pass completed");

    assert_eq!(report.output().entries().len(), 10);
}

#[test]
fn a_decoder_that_panics_fails_the_pass_alone_and_the_host_runs_the_next_one() {
    let panicking = ScriptedDecoder::named("panicking").panicking(0x90);
    let failing_pass = LinearDisassembly::builder()
        .identity(identity())
        .decoder(&panicking)
        .bytes(&[0x90])
        .start(base())
        .build()
        .unwrap();
    let healthy_pass = LinearDisassembly::builder()
        .identity(identity())
        .decoder(&IcedDecoder)
        .bytes(&[0x90])
        .start(base())
        .build()
        .unwrap();
    let host = host(ResourceBounds::default());

    let failure = host.run(&failing_pass, PassTrigger::Requested).unwrap_err();
    let report = host
        .run(&healthy_pass, PassTrigger::Requested)
        .unwrap()
        .continue_value()
        .expect("pass completed");

    assert_eq!(failure.identity(), &identity());
    assert!(
        matches!(failure.kind(), PassFailureKind::Panicked { .. }),
        "{failure}"
    );
    assert_eq!(report.output().instruction_count(), 1);
}

#[test]
fn the_comparison_pass_returns_the_report_under_its_identity() {
    let identity = PassIdentity::built_in("decoder-comparison").unwrap();
    let pass = DecoderComparisonPass::builder()
        .identity(identity.clone())
        .primary(&IcedDecoder)
        .secondary(&YaxpeaxDecoder)
        .bytes(&[0x75, 0x05, 0x90, 0xCC])
        .start(base())
        .build()
        .unwrap();

    let report = host(ResourceBounds::default())
        .run(&pass, PassTrigger::Requested)
        .unwrap()
        .continue_value()
        .expect("pass completed");

    assert_eq!(report.identity(), &identity);
    assert_eq!(report.output().positions(), 3);
    assert_eq!(report.output().disagreements().len(), 2);
    assert_eq!(report.output().unexplained().count(), 0);
}

#[test]
fn the_comparison_pass_stops_at_its_budget() {
    let bytes = vec![0x90; MANY_NOPS];
    let pass = DecoderComparisonPass::builder()
        .identity(PassIdentity::built_in("decoder-comparison").unwrap())
        .primary(&IcedDecoder)
        .secondary(&YaxpeaxDecoder)
        .bytes(&bytes)
        .start(base())
        .build()
        .unwrap();
    let host = host(ResourceBounds::builder().pass_time_budget_ms(0).build());

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert!(matches!(
        failure.kind(),
        PassFailureKind::BudgetExceeded { .. }
    ));
}

#[test]
fn the_comparison_pass_stops_at_the_bound_on_the_disagreements_it_keeps() {
    // Every `jne` is a disagreement of spelling between the real decoders.
    let bytes = [0x75, 0x00].repeat(20);
    let pass = DecoderComparisonPass::builder()
        .identity(PassIdentity::built_in("decoder-comparison").unwrap())
        .primary(&IcedDecoder)
        .secondary(&YaxpeaxDecoder)
        .bytes(&bytes)
        .start(base())
        .build()
        .unwrap();
    let host = host(ResourceBounds::builder().entry_count(5).build());

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert!(
        matches!(
            failure.kind(),
            PassFailureKind::Stopped(PassStop::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::EntryCount,
                limit: 5,
                attempted: 6,
            }))
        ),
        "{failure}"
    );
}

#[test]
fn a_limit_keeps_the_first_entries_of_a_sweep_and_costs_no_more_than_they_do() {
    let bytes = [0x90; MANY_NOPS];
    let pass = LinearDisassembly::builder()
        .identity(identity())
        .decoder(&IcedDecoder)
        .bytes(&bytes)
        .start(base())
        .limit(3)
        .build()
        .unwrap();
    // The memory of three entries and their document, far below that of every byte of the run.
    let host = host(ResourceBounds::builder().pass_memory_bytes(4096).build());

    let report = match host.run(&pass, PassTrigger::Requested) {
        Ok(std::ops::ControlFlow::Continue(report)) => report,
        other => panic!("the sweep of three entries must pass: {:?}", other.err()),
    };

    assert_eq!(report.output().entries().len(), 3);
    assert_eq!(report.output().byte_count(), 3);
}
