use precision_binary_model::ElementCount;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Array extent, distinguishing unavailable evidence from an explicitly empty array.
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
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = ArrayExtentView)]
#[wire_source(error = ArrayExtentSourceError, constructed, buffered_error = ArrayExtentBufferedSourceError)]
pub enum ArrayExtent {
    /// The source declares no constant extent.
    Unknown {},
    /// Constant element count, including zero.
    Known {
        /// Declared number of elements.
        count: ElementCount,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_unknown_extent_is_distinct_from_zero_and_preserves_large_counts() {
        let unknown = ArrayExtent::Unknown {};
        let empty = ArrayExtent::Known {
            count: ElementCount::new(0),
        };
        assert_ne!(unknown, empty);
        for extent in [
            unknown,
            empty,
            ArrayExtent::Known {
                count: ElementCount::new(u64::MAX),
            },
        ] {
            assert_eq!(
                serde_json::from_str::<ArrayExtent>(&serde_json::to_string(&extent).unwrap())
                    .unwrap(),
                extent
            );
        }
        assert!(serde_json::from_str::<ArrayExtent>(r#"{"kind":"unknown","count":"0"}"#).is_err());
    }
}
