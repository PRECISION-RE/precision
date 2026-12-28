use precision_coff_flow::CoffRootedFlow;

use crate::CoffExitEvidence;

/// The places where a walk leaves its section, as evidence of the verdict.
pub(super) fn exit_evidence(flow: &CoffRootedFlow<'_, '_, '_>) -> Vec<CoffExitEvidence> {
    flow.exits
        .iter()
        .map(|exit| CoffExitEvidence {
            from: exit.from,
            destination: exit.destination,
        })
        .collect()
}
