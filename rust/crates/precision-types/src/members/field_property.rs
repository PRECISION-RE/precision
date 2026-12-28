use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Independently asserted property of one source-scoped record field.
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
#[wire(view = FieldPropertyView)]
#[wire_source(error = FieldPropertySourceError, constructed, buffered_error = FieldPropertyBufferedSourceError)]
pub enum FieldProperty {
    /// Explicit presence or removal.
    Presence,
    /// Display name, independent of identity and layout.
    Name,
    /// Referenced semantic type.
    Type,
    /// Bit displacement from the record's start.
    Offset,
    /// Field width in bits, including bit fields.
    Size,
}
impl FieldProperty {
    /// Stable property name used in fact identities.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Presence => "presence",
            Self::Name => "name",
            Self::Type => "type",
            Self::Offset => "offset",
            Self::Size => "size",
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn field_properties_have_distinct_stable_serialized_names() {
        let properties = [
            FieldProperty::Presence,
            FieldProperty::Name,
            FieldProperty::Type,
            FieldProperty::Offset,
            FieldProperty::Size,
        ];
        assert_eq!(
            properties
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            5
        );
        for property in properties {
            let text = format!("\"{}\"", property.name());
            assert_eq!(serde_json::to_string(&property).unwrap(), text);
            assert_eq!(
                serde_json::from_str::<FieldProperty>(&text).unwrap(),
                property
            );
        }
        assert!(serde_json::from_str::<FieldProperty>("\"unknown\"").is_err());
    }
}
