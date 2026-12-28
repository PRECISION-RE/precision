use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Explicit membership of one record field; an unspecified field has no assertion.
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
#[wire(view = FieldPresenceView)]
#[wire_source(error = FieldPresenceSourceError, constructed, buffered_error = FieldPresenceBufferedSourceError)]
pub enum FieldPresence {
    /// The source declares this field.
    Present,
    /// The source explicitly removes this field.
    Absent,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_presence_and_absence_are_distinct_from_missing_information() {
        for (presence, text) in [
            (FieldPresence::Present, "\"present\""),
            (FieldPresence::Absent, "\"absent\""),
        ] {
            assert_eq!(serde_json::to_string(&presence).unwrap(), text);
            assert_eq!(
                serde_json::from_str::<FieldPresence>(text).unwrap(),
                presence
            );
        }
        assert!(serde_json::from_str::<FieldPresence>("null").is_err());
    }
}
