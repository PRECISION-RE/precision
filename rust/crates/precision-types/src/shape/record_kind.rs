use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Declared record category, without implied size or member layout.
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
#[wire(view = RecordKindView)]
#[wire_source(error = RecordKindSourceError, constructed, buffered_error = RecordKindBufferedSourceError)]
pub enum RecordKind {
    /// Structure declaration.
    Structure,
    /// Class declaration.
    Class,
    /// Union declaration with potentially overlapping members.
    Union,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn record_categories_do_not_collapse() {
        let values = [RecordKind::Structure, RecordKind::Class, RecordKind::Union];
        assert_eq!(
            values
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            values.len()
        );
        for value in values {
            assert_eq!(
                serde_json::from_str::<RecordKind>(&serde_json::to_string(&value).unwrap())
                    .unwrap(),
                value
            );
        }
    }
}
