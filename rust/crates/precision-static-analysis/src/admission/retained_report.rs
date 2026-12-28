#[cfg(test)]
use precision_bounded_text::TextValueError;
use precision_cpp::ExceptionCatch;
#[cfg(test)]
use precision_msvc::MsvcMetadataError;
use precision_pass_host::{PassBudget, PassContext, PassStop};
#[cfg(test)]
use std::borrow::Cow;

use super::charge_transfer_resolution;
use crate::{ControlFlowEdge, StaticAnalysis};

/// Admits a complete native report and simultaneously retained buffers under one pass context.
///
/// Accounting charges the root, every collection element, nested owned collection and payload length.
/// This is post-construction logical retention admission, not allocator or intermediate-work accounting.
///
/// # Errors
///
/// A spent cooperative deadline or cumulative entry or memory refusal rejects the whole report.
pub fn admit_retained_report(
    report: &StaticAnalysis,
    buffers: &[usize],
    context: &PassContext,
) -> Result<(), PassStop> {
    admit_retained_report_with_budget(report, buffers, context).map(|_| ())
}

/// Admitted native report with its cumulative logical retention budget.
///
/// # Errors
/// Cooperative deadline or complete retained entry and memory refusal.
pub fn admit_retained_report_with_budget<'a>(
    report: &StaticAnalysis,
    buffers: &[usize],
    context: &'a PassContext,
) -> Result<PassBudget<'a>, PassStop> {
    let mut budget = PassBudget::new(context);
    charge_retained_report(report, buffers, &mut budget)?;
    Ok(budget)
}

/// Complete native report charged into an existing cumulative retention budget.
///
/// # Errors
/// Cooperative deadline or combined entry and memory refusal.
pub fn charge_retained_report(
    report: &StaticAnalysis,
    buffers: &[usize],
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    for length in buffers {
        budget.charge_payload(*length)?;
    }
    budget.charge::<StaticAnalysis>(0)?;
    if let Some(graph) = &report.call_graph {
        budget.charge::<crate::CallGraph>(0)?;
        collection(&graph.functions, budget)?;
        for edge in &graph.edges {
            budget.charge::<crate::CallGraphEdge>(0)?;
            charge_transfer_resolution(edge.transfer.resolution.as_ref(), budget)?;
        }
    }
    collection(&report.function_property_reads, budget)?;
    for function in &report.functions {
        budget.charge::<crate::FunctionCandidate>(0)?;
        collection(&function.evidence, budget)?;
        for block in &function.blocks {
            budget.charge::<crate::BasicBlock>(0)?;
            edges(&block.successors, budget)?;
        }
        charge_transfer_resolution(function.thunk.as_ref(), budget)?;
    }
    edges(&report.references, budget)?;
    collection(&report.diagnostics, budget)?;
    collection(&report.data_references, budget)?;
    for string in &report.strings {
        budget.charge::<crate::StringCandidate>(string.text.len())?;
        collection(&string.references, budget)?;
    }
    for table in &report.jump_tables {
        budget.charge::<crate::JumpTable>(0)?;
        collection(&table.entries, budget)?;
    }
    for class in &report.classes {
        budget.charge::<precision_cpp::RttiClass>(class.decorated_name.as_str().len())?;
        for base in &class.bases {
            budget.charge::<precision_cpp::RttiBase>(base.decorated_name.as_str().len())?;
        }
    }
    for table in &report.virtual_tables {
        budget.charge::<precision_cpp::VirtualTable>(0)?;
        collection(&table.object_writes, budget)?;
        collection(&table.methods, budget)?;
    }
    for function in &report.exception_functions {
        budget.charge::<precision_cpp::ExceptionFunction>(0)?;
        collection(&function.registrations, budget)?;
        collection(&function.unwind, budget)?;
        for region in &function.tries {
            budget.charge::<precision_cpp::ExceptionTry>(0)?;
            catches(&region.catches, budget)?;
        }
        if let Some(specification) = &function.specification {
            budget.charge::<precision_cpp::ExceptionSpecification>(0)?;
            catches(&specification.types, budget)?;
        }
    }
    for record in &report.throw_infos {
        budget.charge::<precision_cpp::ThrowInfo>(0)?;
        for catchable in &record.catchable_types {
            budget
                .charge::<precision_cpp::CatchableType>(catchable.decorated_name.as_str().len())?;
        }
    }
    for diagnostic in &report.metadata_diagnostics {
        let payload = super::metadata_payload::metadata_error_payload(&diagnostic.cause);
        budget.charge::<precision_msvc::MsvcMetadataDiagnostic>(payload)?;
    }
    for function in &report.seh_functions {
        budget.charge::<precision_msvc::Seh4Function>(0)?;
        collection(&function.table.observed_states, budget)?;
        collection(&function.table.records, budget)?;
        collection(&function.state_writes, budget)?;
        collection(&function.handler_calls, budget)?;
    }
    collection(&report.seh_registrations, budget)?;
    for diagnostic in &report.seh_diagnostics {
        let payload = match &diagnostic.cause {
            precision_msvc::SehScopeError::Mapping(cause) => {
                super::metadata_payload::metadata_error_payload(cause)
            }
            _ => 0,
        };
        budget.charge::<precision_msvc::SehMetadataDiagnostic>(payload)?;
        collection(&diagnostic.state_writes, budget)?;
        collection(&diagnostic.handler_calls, budget)?;
    }
    budget.checkpoint()?;
    Ok(())
}

fn collection<T>(elements: &[T], budget: &mut PassBudget<'_>) -> Result<(), PassStop> {
    for _ in elements {
        budget.charge::<T>(0)?;
    }
    Ok(())
}

fn edges(edges: &[ControlFlowEdge], budget: &mut PassBudget<'_>) -> Result<(), PassStop> {
    for edge in edges {
        budget.charge::<ControlFlowEdge>(0)?;
        charge_transfer_resolution(edge.resolution.as_ref(), budget)?;
    }
    Ok(())
}

fn catches(catches: &[ExceptionCatch], budget: &mut PassBudget<'_>) -> Result<(), PassStop> {
    for catch in catches {
        budget.charge::<ExceptionCatch>(
            catch
                .decorated_name
                .as_ref()
                .map_or(0, |name| name.as_str().len()),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{ResourceBound, ResourceBounds};

    fn empty() -> StaticAnalysis {
        StaticAnalysis::builder()
            .functions(Vec::new())
            .references(Vec::new())
            .diagnostics(Vec::new())
            .build()
    }

    #[test]
    fn root_and_all_simultaneous_buffers_share_memory_admission() {
        let report = empty();
        let bounds = ResourceBounds::default();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        assert!(admit_retained_report(&report, &[], &context).is_ok());
        assert!(matches!(
            admit_retained_report(&report, &[usize::MAX, 1], &context),
            Err(PassStop::Bound(_))
        ));
        let bounds = ResourceBounds::builder().entry_count(0).build();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        assert!(matches!(
            admit_retained_report(&report, &[], &context),
            Err(PassStop::Bound(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: ResourceBound::EntryCount,
                    ..
                }
            ))
        ));
    }

    #[test]
    fn owned_string_and_diagnostic_bytes_use_exact_combined_memory_admission() {
        let diagnostic = precision_msvc::MsvcMetadataDiagnostic::builder()
            .address(precision_binary_model::VirtualAddress::new(0))
            .cause(MsvcMetadataError::NameValue {
                address: precision_binary_model::VirtualAddress::new(0),
                source: TextValueError::Empty {
                    label: Cow::Owned("label".to_owned()),
                },
            })
            .build();
        let invalid_name = vec![0xff, 0x20, 0x21, 0x22, 0x23];
        let encoding_diagnostic = precision_msvc::MsvcMetadataDiagnostic::builder()
            .address(precision_binary_model::VirtualAddress::new(1))
            .cause(MsvcMetadataError::NameEncoding {
                address: precision_binary_model::VirtualAddress::new(1),
                source: String::from_utf8(invalid_name.clone()).unwrap_err(),
            })
            .build();
        let report = StaticAnalysis::builder()
            .functions(Vec::new())
            .references(Vec::new())
            .diagnostics(Vec::new())
            .strings(vec![
                crate::StringCandidate::builder()
                    .address(precision_binary_model::VirtualAddress::new(0))
                    .encoding(crate::StringEncoding::Ascii)
                    .text("text".to_owned())
                    .references(Vec::new())
                    .build(),
            ])
            .metadata_diagnostics(vec![diagnostic, encoding_diagnostic])
            .build();
        let required = size_of::<StaticAnalysis>()
            + size_of::<crate::StringCandidate>()
            + 2 * size_of::<precision_msvc::MsvcMetadataDiagnostic>()
            + 4 * precision_pass_host::COLLECTION_OVERHEAD_BYTES
            + "text".len()
            + "label".len()
            + invalid_name.len()
            + 7
            + 11;
        for (memory, accepted) in [(required, true), (required - 1, false)] {
            let bounds = ResourceBounds::builder()
                .pass_memory_bytes(u64::try_from(memory).unwrap())
                .entry_count(4)
                .build();
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            assert_eq!(
                admit_retained_report(&report, &[7, 11], &context).is_ok(),
                accepted
            );
        }
    }

    #[test]
    fn nested_transfer_paths_and_evidence_count_toward_the_same_entry_limit() {
        let address = precision_binary_model::VirtualAddress::new(0);
        let resolution = crate::TransferResolution::builder()
            .path(vec![address; 3])
            .destination(crate::TransferDestination::Undecoded(address))
            .build();
        let edge = crate::ControlFlowEdge::builder()
            .source(address)
            .kind(crate::EdgeKind::Branch)
            .resolution(resolution)
            .build();
        let block = crate::BasicBlock::builder()
            .start(address)
            .end_exclusive(address)
            .successors(vec![edge])
            .build();
        let evidence = crate::SeedEvidence::builder()
            .origin(crate::SeedOrigin::EntryPoint)
            .build();
        let function = crate::FunctionCandidate::builder()
            .entry(address)
            .evidence(vec![evidence; 2])
            .blocks(vec![block])
            .build();
        let report = StaticAnalysis::builder()
            .functions(vec![function])
            .references(Vec::new())
            .diagnostics(Vec::new())
            .build();
        for (entries, accepted) in [(10, true), (9, false)] {
            let bounds = ResourceBounds::builder().entry_count(entries).build();
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            assert_eq!(
                admit_retained_report(&report, &[], &context).is_ok(),
                accepted
            );
        }
    }

    #[test]
    fn even_an_empty_report_observes_the_deadline() {
        let bounds = ResourceBounds::builder().pass_time_budget_ms(0).build();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        assert!(matches!(
            admit_retained_report(&empty(), &[], &context),
            Err(PassStop::DeadlineReached)
        ));
    }
}
