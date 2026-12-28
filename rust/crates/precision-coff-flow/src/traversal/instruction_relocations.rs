use object::LittleEndian;
use precision_coff::{CoffRelocationField, CoffRelocationIndex, CoffRelocationRecord};
use precision_decoder::TypedInstruction;
use precision_pass_host::PassBudget;

use crate::{CoffFlowError, CoffFlowIssue};

pub(super) fn collect_instruction_relocations<'data>(
    index: &CoffRelocationIndex<'data>,
    start: u64,
    end: u64,
    typed: TypedInstruction,
    budget: &mut PassBudget<'_>,
) -> Result<(Vec<CoffRelocationRecord<'data>>, Vec<CoffFlowIssue>), CoffFlowError> {
    let mut intersections = Vec::new();
    let mut issues = Vec::new();
    let mut previous_end = 0;
    let mut previous_ordinal = 0;
    for record in index.overlapping(start, end) {
        budget.checkpoint()?;
        let CoffRelocationField::Encoded { bytes, .. } = record.field else {
            continue;
        };
        let offset = field_start(record);
        let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        budget.charge_storage::<CoffRelocationRecord<'data>>(0)?;
        intersections.push(*record);
        if offset < previous_end {
            add_issue(
                &mut issues,
                CoffFlowIssue::OverlappingRelocations {
                    first: previous_ordinal,
                    second: record.ordinal,
                },
                budget,
            )?;
        }
        if offset + length > previous_end {
            previous_end = offset + length;
            previous_ordinal = record.ordinal;
        }
        if typed.byte_fields().is_some_and(|fields| {
            !fields
                .spans()
                .any(|span| start + span.offset().get() == offset && span.length().get() == length)
        }) {
            add_issue(
                &mut issues,
                CoffFlowIssue::RelocationOperandMismatch {
                    ordinal: record.ordinal,
                },
                budget,
            )?;
        }
    }
    if let Some(fields) = typed.byte_fields() {
        if fields.length() != typed.length() {
            add_issue(&mut issues, CoffFlowIssue::InconsistentByteFields, budget)?;
        }
    } else if !intersections.is_empty() {
        add_issue(&mut issues, CoffFlowIssue::UnknownByteFields, budget)?;
    }
    Ok((intersections, issues))
}

pub(super) fn field_start(record: &CoffRelocationRecord<'_>) -> u64 {
    u64::from(record.raw.virtual_address.get(LittleEndian))
}

pub(super) fn add_issue(
    issues: &mut Vec<CoffFlowIssue>,
    issue: CoffFlowIssue,
    budget: &mut PassBudget<'_>,
) -> Result<(), CoffFlowError> {
    budget.charge::<CoffFlowIssue>(0)?;
    issues.push(issue);
    Ok(())
}
