use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Whether an assertion permits members beyond those it names.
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
#[wire(view = SetExtentView)]
#[wire_source(error = SetExtentSourceError, constructed, buffered_error = SetExtentBufferedSourceError)]
pub enum SetExtent {
    /// Named members are present; unnamed membership is unspecified.
    Open,
    /// Exactly the named members are present; every other member is excluded.
    Closed,
}

impl SetExtent {
    /// Explicit inclusion or the closed extent's implicit exclusion.
    pub(crate) const fn membership(self, explicit: bool) -> Option<super::Membership> {
        if explicit {
            Some(super::Membership::Included)
        } else if matches!(self, Self::Closed) {
            Some(super::Membership::Excluded)
        } else {
            None
        }
    }

    /// Stable name used by canonical claim identifiers.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extent_names_and_stored_forms_match() {
        for extent in [SetExtent::Open, SetExtent::Closed] {
            let json = serde_json::to_string(&extent).unwrap();
            assert_eq!(json, format!("\"{}\"", extent.name()));
            assert_eq!(serde_json::from_str::<SetExtent>(&json).unwrap(), extent);
        }
    }
}
