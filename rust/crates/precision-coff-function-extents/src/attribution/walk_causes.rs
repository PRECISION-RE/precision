use precision_coff_flow::{CoffFlowExitDestination, CoffFlowIssue, CoffRootedFlow};

use crate::CoffExtentCause;

/// Walk facts split into the conflicts that refuse an owner and the coverage limits that only report.
#[derive(Debug, Default)]
pub(crate) struct WalkCauses {
    /// Conflicts with the extent, which refuse qualification.
    pub(crate) conflicts: Vec<CoffExtentCause>,
    /// Unresolved facts that lower coverage without refusing the sole owner.
    pub(crate) lower_bound: Vec<CoffExtentCause>,
}

impl WalkCauses {
    /// Appends the causes of another walk of the same root.
    pub(crate) fn absorb(&mut self, other: WalkCauses) {
        self.conflicts.extend(other.conflicts);
        self.lower_bound.extend(other.lower_bound);
    }
}

/// Whether a walk fact contradicts the extent, rather than leaving some of its bytes unproven.
fn is_conflict(issue: &CoffFlowIssue) -> bool {
    matches!(
        issue,
        CoffFlowIssue::UnbackedTarget { .. }
            | CoffFlowIssue::InstructionInterior { .. }
            | CoffFlowIssue::InstructionOverlap { .. }
            | CoffFlowIssue::TruncatedExtent { .. }
            | CoffFlowIssue::InconsistentByteFields
            | CoffFlowIssue::RelocationOperandMismatch { .. }
            | CoffFlowIssue::UnknownRelocationWidth { .. }
            | CoffFlowIssue::OverlappingRelocations { .. }
            | CoffFlowIssue::TableEntryInsideInstruction { .. }
            | CoffFlowIssue::TableIndexOutsideSegment { .. }
            | CoffFlowIssue::ByteMapBeyondBacking { .. }
            | CoffFlowIssue::ByteMapEntryMismatch { .. }
    )
}

/// Every fact of a walk, classified as a conflict or as a coverage limit, each at its offset.
pub(crate) fn walk_causes(flow: &CoffRootedFlow<'_, '_, '_>) -> WalkCauses {
    let mut causes = WalkCauses::default();
    for (offset, issue) in &flow.refused {
        push(&mut causes, *offset, *issue);
    }
    for (offset, instruction) in &flow.instructions {
        let exits_here = flow.exits.iter().any(|exit| exit.from == *offset);
        for issue in &instruction.issues {
            let relocated_exit =
                matches!(issue, CoffFlowIssue::RelocatedTransfer { .. }) && exits_here;
            if !relocated_exit {
                push(&mut causes, *offset, *issue);
            }
        }
    }
    for exit in &flow.exits {
        if matches!(exit.destination, CoffFlowExitDestination::Unresolved) {
            causes.lower_bound.push(CoffExtentCause::LowerBound {
                offset: exit.from,
                issue: None,
            });
        }
    }
    for table in &flow.tables {
        for issue in &table.conflicts {
            push(&mut causes, table.from, *issue);
        }
    }
    for map in &flow.byte_maps {
        for issue in &map.conflicts {
            push(&mut causes, map.from, *issue);
        }
    }
    causes
}

fn push(causes: &mut WalkCauses, offset: precision_coff::CoffSectionOffset, issue: CoffFlowIssue) {
    if is_conflict(&issue) {
        causes
            .conflicts
            .push(CoffExtentCause::Conflict { offset, issue });
    } else {
        causes.lower_bound.push(CoffExtentCause::LowerBound {
            offset,
            issue: Some(issue),
        });
    }
}
