use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_static_analysis::{FunctionCandidate, SeedOrigin, StaticAnalysis};

/// Entries that a declaration, data or the code of another such entry states.
///
/// The routines only their place supports are left out, with the entries only those routines call.
pub(crate) fn stated_entries(report: &StaticAnalysis) -> Vec<VirtualAddress> {
    let mut stated = Vec::new();
    let mut instructions = BTreeSet::new();
    loop {
        let known = stated.len();
        for function in &report.functions {
            let is_stated = function
                .evidence
                .iter()
                .any(|evidence| match evidence.origin {
                    SeedOrigin::UnreachedCode => false,
                    SeedOrigin::DirectCall
                    | SeedOrigin::JumpTarget
                    | SeedOrigin::OperandAddress => evidence
                        .source
                        .is_some_and(|source| instructions.contains(&source)),
                    _ => true,
                });
            if is_stated && !stated.contains(&function.entry) {
                stated.push(function.entry);
                instructions.extend(addresses(function));
            }
        }
        if stated.len() == known {
            stated.sort_unstable();
            return stated;
        }
    }
}

fn addresses(function: &FunctionCandidate) -> impl Iterator<Item = VirtualAddress> + '_ {
    function
        .blocks
        .iter()
        .flat_map(|block| block.start.get()..block.end_exclusive.get())
        .map(VirtualAddress::new)
}
