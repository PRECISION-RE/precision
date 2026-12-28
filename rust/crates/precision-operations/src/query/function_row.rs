use precision_binary_model::{ImageStage, VirtualAddress};
use precision_claims::ClaimId;
use precision_static_analysis::{SeedOrigin, TransferResolution};

use super::{FunctionReturn, RowSupport};

/// One name of a function, with the stage it was set at and the claims that assert it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionName {
    /// The name.
    pub text: String,
    /// Whether it is the primary name, an alias or a candidate of a tie.
    pub role: FunctionNameRole,
    /// Stage of the address the name was set at.
    pub stage: ImageStage,
    /// Claims asserting the name.
    pub claims: Vec<ClaimId>,
}

/// The standing of a name among the names of one function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunctionNameRole {
    /// The effective primary name.
    Primary,
    /// A name kept beside the primary one.
    Alias,
    /// One of the tied primary names, none of which is effective.
    Contested,
}

/// One function: a report candidate, or an entry claims give coverage to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionRow {
    /// Runtime address of the entry.
    pub entry: VirtualAddress,
    /// Names the effective facts give the entry, at either stage.
    pub names: Vec<FunctionName>,
    /// Where an entry-jump thunk hypothesis leads.
    pub thunk: Option<TransferResolution>,
    /// `module!symbol` of the import a thunk reaches; a name of the image, not a claim.
    pub import: Option<String>,
    /// Evidence that introduced the report candidate, empty for an entry only claims give.
    pub seed_origins: Vec<SeedOrigin>,
    /// Blocks of the report candidate, absent for an entry only claims give.
    pub block_count: Option<u64>,
    /// Return properties effective claims give the entry, one for each stage and candidate.
    pub returns: Vec<FunctionReturn>,
    /// Whether the report alone gives the entry its coverage, or claims do, or claims disagree.
    pub coverage: RowSupport,
    /// Claims stating its coverage.
    pub coverage_claims: Vec<ClaimId>,
}
