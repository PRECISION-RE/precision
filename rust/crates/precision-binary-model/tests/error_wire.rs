//! Serde-exact wire spelling of every branch of the binary error enums.

#![expect(
    clippy::unwrap_used,
    reason = "the fixture constructors are finite and valid by construction"
)]

use std::ops::ControlFlow;

use precision_binary_model::{
    AddressRange, ByteCount, DecodeError, FileOffset, InstructionByteSpan,
    InstructionEncodingError, InstructionLength, StageMappingError, VirtualAddress,
};
use precision_fixtures::finite_json;
use precision_wire_model::{Projection, WireNode, WireValue, project};

fn span(offset: u64, length: u64) -> InstructionByteSpan {
    InstructionByteSpan::builder()
        .offset(ByteCount::new(offset))
        .length(ByteCount::new(length))
        .build()
        .unwrap()
}

fn decode_errors() -> Vec<DecodeError> {
    vec![
        DecodeError::NoBytes,
        DecodeError::Truncated,
        DecodeError::Invalid,
        DecodeError::Encoding(InstructionEncodingError::Empty {
            offset: ByteCount::new(3),
        }),
        DecodeError::Encoding(InstructionEncodingError::EndOverflow {
            offset: ByteCount::new(u64::MAX),
            length: ByteCount::new(2),
        }),
        DecodeError::Encoding(InstructionEncodingError::ArchitecturalWidth {
            offset: ByteCount::new(1),
            length: ByteCount::new(16),
        }),
        DecodeError::Encoding(InstructionEncodingError::OutsideInstruction {
            span: span(1, 2),
            instruction: InstructionLength::new(2).unwrap(),
        }),
        DecodeError::Encoding(InstructionEncodingError::Overlap {
            first: span(0, 2),
            second: span(1, 2),
        }),
    ]
}

fn stage_mapping_errors() -> Vec<StageMappingError> {
    let file = |start, length| {
        AddressRange::builder()
            .start(FileOffset::new(start))
            .length(length)
            .build()
            .unwrap()
    };
    let runtime = |start, length| {
        AddressRange::builder()
            .start(VirtualAddress::new(start))
            .length(length)
            .build()
            .unwrap()
    };
    vec![
        StageMappingError::EmptySegment,
        StageMappingError::SegmentLengthMismatch {
            file_length: 1,
            runtime_length: u64::MAX,
        },
        StageMappingError::OverlappingFileRanges {
            first: file(0, 4),
            second: file(2, 4),
        },
        StageMappingError::OverlappingRuntimeRanges {
            first: runtime(0x1000, 4),
            second: runtime(0x1002, 4),
        },
        StageMappingError::FileOffsetOutsideMappedRanges {
            offset: FileOffset::new(9),
        },
        StageMappingError::RuntimeAddressOutsideMappedRanges {
            address: VirtualAddress::new(0x9000),
        },
    ]
}

/// Counts the leaves of the projection and stops after the `stop_after`th one.
fn visit_leaves(node: WireNode<'_>, stop_after: usize, leaves: &mut usize) -> ControlFlow<()> {
    match node {
        WireNode::Object(object) => {
            object.visit_members(&mut |_, child| visit_leaves(child, stop_after, leaves))
        }
        WireNode::Sequence(sequence) => {
            sequence.visit_elements(&mut |child| visit_leaves(child, stop_after, leaves))
        }
        _ => {
            *leaves += 1;
            if *leaves == stop_after {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        }
    }
}

/// Every stop position inside the projection ends it exactly there, the last leaf included.
fn assert_every_stop_position_is_exact<V: WireValue>(value: &V) {
    let mut total = 0;
    assert_eq!(
        project(value, &mut |node| visit_leaves(
            node,
            usize::MAX,
            &mut total
        )),
        Ok(Projection::Completed)
    );
    assert_ne!(total, 0, "every branch delivers at least one leaf");
    for stop_after in 1..=total {
        let mut leaves = 0;
        assert_eq!(
            project(value, &mut |node| visit_leaves(
                node,
                stop_after,
                &mut leaves
            )),
            Ok(Projection::Stopped)
        );
        assert_eq!(leaves, stop_after);
    }
}

#[test]
fn every_decode_error_branch_matches_the_serde_spelling() {
    for error in decode_errors() {
        let actual = finite_json(&error.wire_view());
        assert_eq!(actual, serde_json::to_value(error).unwrap());
    }
}

#[test]
fn every_stage_mapping_error_branch_matches_the_serde_spelling() {
    for error in stage_mapping_errors() {
        let actual = finite_json(&error.wire_view());
        assert_eq!(actual, serde_json::to_value(error).unwrap());
    }
}

#[test]
fn a_stop_at_any_position_of_a_decode_error_ends_the_projection_there() {
    for error in decode_errors() {
        assert_every_stop_position_is_exact(&error.wire_view());
    }
}

#[test]
fn a_stop_at_any_position_of_a_stage_mapping_error_ends_the_projection_there() {
    for error in stage_mapping_errors() {
        assert_every_stop_position_is_exact(&error.wire_view());
    }
}
