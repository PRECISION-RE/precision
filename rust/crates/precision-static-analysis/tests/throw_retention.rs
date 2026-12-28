//! Retention accounting of the throw records that a static report keeps.
#![allow(clippy::unwrap_used, reason = "synthetic report assertions")]

use precision_binary_model::VirtualAddress;
use precision_cpp::{CatchableType, CppTypeName, MemberDisplacement, ThrowInfo};
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{StaticAnalysis, charge_retained_report};

/// Above every entry count and byte count that the reports of these tests ask for.
const SEARCH_BOUND: u64 = 1 << 20;

fn catchable_type(name: &str) -> CatchableType {
    CatchableType::builder()
        .descriptor(VirtualAddress::new(0x1000))
        .properties(0)
        .type_descriptor(VirtualAddress::new(0x2000))
        .decorated_name(CppTypeName::new(name).unwrap())
        .displacement(
            MemberDisplacement::builder()
                .member_offset(0)
                .vbtable_pointer_offset(-1)
                .vbtable_entry_offset(0)
                .build(),
        )
        .size_or_offset(4)
        .build()
}

fn record(catchable_types: Vec<CatchableType>) -> ThrowInfo {
    ThrowInfo::builder()
        .descriptor(VirtualAddress::new(0x3000))
        .attributes(0)
        .catchable_type_array(VirtualAddress::new(0x4000))
        .declared_catchable_types(u32::try_from(catchable_types.len()).unwrap())
        .catchable_types(catchable_types)
        .build()
}

fn report(throw_infos: Vec<ThrowInfo>) -> StaticAnalysis {
    StaticAnalysis::builder()
        .functions(Vec::new())
        .references(Vec::new())
        .diagnostics(Vec::new())
        .throw_infos(throw_infos)
        .build()
}

/// Whether the report is admitted under `bounds`.
fn admitted(report: &StaticAnalysis, bounds: ResourceBounds) -> bool {
    let context =
        precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
    charge_retained_report(report, &[], &mut PassBudget::new(&context)).is_ok()
}

/// The smallest capacity that admits the report, under the bounds that `bounds` builds from a capacity.
fn smallest(report: &StaticAnalysis, bounds: impl Fn(u64) -> ResourceBounds) -> u64 {
    let (mut low, mut high) = (0_u64, SEARCH_BOUND);
    while low < high {
        let middle = low + (high - low) / 2;
        if admitted(report, bounds(middle)) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

fn entries(report: &StaticAnalysis) -> u64 {
    smallest(report, |capacity| {
        ResourceBounds::builder().entry_count(capacity).build()
    })
}

fn memory(report: &StaticAnalysis) -> u64 {
    smallest(report, |capacity| {
        ResourceBounds::builder()
            .pass_memory_bytes(capacity)
            .build()
    })
}

#[test]
fn each_throw_record_and_each_of_its_catchable_types_is_one_retained_entry() {
    let kept = report(vec![
        record(vec![catchable_type(".H"), catchable_type(".M")]),
        record(vec![catchable_type(".N")]),
    ]);
    assert_eq!(entries(&kept), entries(&report(Vec::new())) + 2 + 3);
}

#[test]
fn the_decorated_names_of_the_catchable_types_are_retained_memory() {
    let short = report(vec![record(vec![catchable_type(".H")])]);
    let long = report(vec![record(vec![catchable_type(".?AVlength_error@std@@")])]);
    let name_bytes = (".?AVlength_error@std@@".len() - ".H".len()) as u64;
    assert_eq!(memory(&long), memory(&short) + name_bytes);
}
