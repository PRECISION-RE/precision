use precision_coff::CoffSectionOffset;
use precision_coff_flow::CoffFlowExitDestination;

/// A place where a walk leaves the declaring section, with the destination that it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoffExitEvidence {
    /// Section offset of the instruction that leaves the walk.
    pub from: CoffSectionOffset,
    /// Destination of the exit, as the walk resolved it.
    pub destination: CoffFlowExitDestination,
}
