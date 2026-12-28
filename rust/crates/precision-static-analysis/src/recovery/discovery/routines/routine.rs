use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;

/// What the reading of a routine shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::recovery) enum RoutineFact {
    /// The code calls or jumps to a known entry, or calls an import.
    UsesKnownEntry,
    /// A path enters recovered code past its entry, as an inner block does.
    JoinsKnownCode,
    /// An earlier branch reaches the entry or joins its straight path to an indexed jump.
    EnteredByBranch,
    /// The code is one jump to a known entry, as the entries of a table of jumps are.
    IsJumpToKnownEntry,
    /// The code uses the stack or the registers of its caller as no function does.
    ///
    /// It is then a block of a function, which can still tell where the next one starts.
    MisusesItsCaller,
    /// The code uses the value its caller left in the accumulator, as no usual convention lets it.
    TakesAccumulator,
    /// A path restores the stack and returns over the arguments it read.
    ReleasesReadArgument,
    /// A path runs on into a known entry, as the last block of a function does.
    RunsIntoEntry,
    /// A path takes a part of the stack, which every path gives back.
    KeepsItsOwnStack,
    /// A path returns or jumps away.
    Leaves,
    /// A path calls.
    Calls,
}

/// Code that stands as a routine of its own.
#[derive(Debug, Clone)]
pub(in crate::recovery) struct Routine {
    pub(super) facts: BTreeSet<RoutineFact>,
    /// First address after the unbroken run of instructions that starts at the entry.
    pub(in crate::recovery) end: VirtualAddress,
    /// Destinations of its conditional branches that lie outside this run.
    pub(super) branch_targets: Vec<VirtualAddress>,
    /// Entries that the code would use if they were known.
    pub(in crate::recovery) awaited: Vec<VirtualAddress>,
}

impl Routine {
    /// An independent body that restores its stack and releases arguments it read.
    pub(in crate::recovery) fn returns_over_arguments(&self) -> bool {
        self.shows(RoutineFact::ReleasesReadArgument)
            && self.shows(RoutineFact::KeepsItsOwnStack)
            && !self.shows(RoutineFact::JoinsKnownCode)
            && !self.shows(RoutineFact::RunsIntoEntry)
    }

    pub(in crate::recovery) fn shows(&self, fact: RoutineFact) -> bool {
        self.facts.contains(&fact)
    }
}
