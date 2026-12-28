use precision_binary_model::StageAddress;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Interpretation of one table entry's stored address or displacement.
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
#[wire(view = SwitchEntryEncodingView)]
#[wire_source(error = SwitchEntryEncodingSourceError, constructed, buffered_error = SwitchEntryEncodingBufferedSourceError)]
pub enum SwitchEntryEncoding {
    /// An unsigned entry contains the destination address directly.
    Absolute {},
    /// A signed entry contains a displacement from an explicit base.
    Relative {
        /// Base added to the sign-extended stored displacement.
        base: StageAddress,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::VirtualAddress;
    #[test]
    fn absolute_and_relative_interpretations_remain_distinct_in_storage() {
        let relative = SwitchEntryEncoding::Relative {
            base: StageAddress::RuntimeImage(VirtualAddress::new(7)),
        };
        for encoding in [SwitchEntryEncoding::Absolute {}, relative] {
            assert_eq!(
                serde_json::from_str::<SwitchEntryEncoding>(
                    &serde_json::to_string(&encoding).unwrap()
                )
                .unwrap(),
                encoding
            );
        }
        assert_ne!(
            serde_json::to_value(relative).unwrap(),
            serde_json::to_value(SwitchEntryEncoding::Absolute {}).unwrap()
        );
        assert!(
            serde_json::from_str::<SwitchEntryEncoding>(r#"{"kind":"absolute","base":null}"#)
                .is_err()
        );
    }
}
