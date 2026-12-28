use serde::Serialize;

/// What became of one claim in arbitration; arbitration never removes a claim, it only places it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimStanding {
    /// The claim supports the effective value, or is kept beside it as an alias or a comment.
    Effective,
    /// Some asserted memberships are effective; others are overruled or unresolved.
    PartiallyEffective,
    /// Applicable, but rejected by a better ranked claim or contradictory evidence.
    Overruled,
    /// The claim is among equally ranked claims the evidence cannot separate; the value is unresolved.
    Tied,
    /// The target input is not under analysis or the source anchor does not match the target image.
    Inapplicable,
    /// An attributed source control disables the applicable retained assertion.
    Disabled,
    /// The policy gives the claim no rank.
    Unranked,
    /// The producer retracted the claim.
    Retracted,
}
