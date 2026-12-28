use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Presence or absence of one member in a set assertion.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(rename_all = "snake_case")]
#[wire(view = MembershipView)]
#[wire_source(error = MembershipSourceError, constructed, buffered_error = MembershipBufferedSourceError)]
pub enum Membership {
    /// The assertion includes this member.
    Included,
    /// The assertion excludes this member.
    Excluded,
}

impl Membership {
    /// Stable membership name used by canonical identifiers.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Included => "included",
            Self::Excluded => "excluded",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn included_and_excluded_memberships_remain_distinct_in_storage() {
        for (membership, json) in [
            (Membership::Included, "\"included\""),
            (Membership::Excluded, "\"excluded\""),
        ] {
            assert_eq!(serde_json::to_string(&membership).unwrap(), json);
            assert_eq!(format!("\"{}\"", membership.name()), json);
            assert_eq!(
                serde_json::from_str::<Membership>(json).unwrap(),
                membership
            );
        }
    }
}
