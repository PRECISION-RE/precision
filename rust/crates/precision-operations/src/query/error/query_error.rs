use precision_binary_model::{FileOffset, InputIdentity, VirtualAddress};
use precision_resource_bounds::ResourceBound;
use thiserror::Error;

/// Why a focused query gives no answer.
#[derive(Debug, Error)]
pub enum QueryError {
    /// The store holds no report of this build for these parameters under the current facts.
    #[error(
        "this build of the program has no stored report of input {input} for these parameters under the current \
         facts: run analyze-static with the summary view (--view summary on the command line) and the same input, \
         entry points, minimum string length and resource settings; a report stored earlier may have been evicted \
         to keep the stored values within {bound} of {limit} bytes"
    )]
    ReportMissing {
        /// Input the query names.
        input: InputIdentity,
        /// The bound that evicts stored reports.
        bound: ResourceBound,
        /// Its configured limit.
        limit: u64,
    },
    /// A provider of this build has no attestation, so it stores no report and reads none.
    #[error("this build stores no report, so analyze-static cannot prepare one for a query")]
    ReportUnavailable(#[source] precision_journal::ProviderAttestationError),
    /// A name pattern is refused.
    #[error(transparent)]
    Pattern(#[from] super::PatternError),
    /// A query spent the time budget of its pass.
    #[error("{activity} exceeded {bound} of {limit} ms")]
    TimeBudget {
        /// What the budget ended.
        activity: super::TimedActivity,
        /// The bound spent.
        bound: ResourceBound,
        /// Its configured limit.
        limit: u64,
    },
    /// The store answered that the held report is current while the query held none.
    #[error("the stored report read kept a held report that the query does not hold")]
    HeldWithoutReport,
    /// The queried file offset names no address of the image.
    #[error("the file offset {:#x} is mapped nowhere in the image", offset.get())]
    OffsetUnmapped {
        /// Offset the query names.
        offset: FileOffset,
    },
    /// The queried address lies outside the image and no function holds it.
    #[error("{:#010x} lies outside the image", address.get())]
    AddressOutsideImage {
        /// Runtime address the query names.
        address: VirtualAddress,
    },
    /// The file holds no byte at the queried address and no function holds it.
    #[error("the file holds no byte at {:#010x}, so there is no code to show", address.get())]
    AddressWithoutFileBytes {
        /// Runtime address the query names.
        address: VirtualAddress,
    },
    /// Neither the report nor a claim gives a function at the queried address.
    #[error(
        "no function of the report or of the claims holds {:#010x}: disassemble-range shows the bytes at an address",
        address.get()
    )]
    NoFunction {
        /// Runtime address the query names.
        address: VirtualAddress,
    },
    /// The coverage of the function names no byte the file holds.
    #[error("the file holds no byte of the code of the function at {:#010x}", entry.get())]
    FunctionWithoutFileBytes {
        /// Entry of the function.
        entry: VirtualAddress,
    },
    /// The range names no byte the file holds.
    #[error("the file holds no byte between {:#010x} and {:#010x}", first.get(), last.get())]
    RangeWithoutFileBytes {
        /// First address of the range.
        first: VirtualAddress,
        /// Last address of the range.
        last: VirtualAddress,
    },
}
