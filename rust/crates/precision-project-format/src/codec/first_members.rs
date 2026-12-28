use std::{
    borrow::Cow,
    collections::{BTreeMap, btree_map::Entry},
};

use serde::{Serialize, ser::SerializeMap};
use serde_content::{Data, Value};

use super::{RecordError, content_walk::visit_values};

/// Keeps the first member of every repeated named field and every repeated map name in the whole tree.
///
/// A map key is named by its canonical member name, so keys that name the same member collapse to one.
/// Every dropped value is still written in canonical form, so invalid content in a repeated member is refused.
pub(super) fn retain_first_members(value: &mut Value<'_>) -> Result<(), RecordError> {
    visit_values(value, &mut retain_in_value)
}

fn retain_in_value(value: &mut Value<'_>) -> Result<(), RecordError> {
    match value {
        Value::Struct(value) => retain_in_data(&mut value.data),
        Value::Enum(value) => retain_in_data(&mut value.data),
        Value::Map(members) => retain_map_members(members),
        Value::Unit
        | Value::Bool(_)
        | Value::Char(_)
        | Value::String(_)
        | Value::Bytes(_)
        | Value::Number(_)
        | Value::Option(_)
        | Value::Seq(_)
        | Value::Tuple(_) => Ok(()),
    }
}

fn retain_in_data(data: &mut Data<'_>) -> Result<(), RecordError> {
    match data {
        Data::Struct { fields } => retain_first_fields(fields),
        Data::Unit | Data::NewType { .. } | Data::Tuple { .. } => Ok(()),
    }
}

fn retain_first_fields(
    fields: &mut Vec<(Cow<'static, str>, Value<'_>)>,
) -> Result<(), RecordError> {
    *fields = keep_first(std::mem::take(fields))?.into_iter().collect();
    Ok(())
}

fn retain_map_members<'a>(members: &mut Vec<(Value<'a>, Value<'a>)>) -> Result<(), RecordError> {
    let named = std::mem::take(members)
        .into_iter()
        .map(|(key, value)| Ok((member_name(&key)?, value)))
        .collect::<Result<Vec<_>, RecordError>>()?;
    *members = keep_first(named)?
        .into_iter()
        .map(|(name, value)| (Value::String(name.into()), value))
        .collect();
    Ok(())
}

/// Keeps the first value of every name; every later value is written canonically before it is dropped.
fn keep_first<K: Ord, V: Serialize>(
    entries: impl IntoIterator<Item = (K, V)>,
) -> Result<BTreeMap<K, V>, RecordError> {
    let mut canonical = BTreeMap::new();
    for (name, value) in entries {
        match canonical.entry(name) {
            Entry::Vacant(slot) => {
                slot.insert(value);
            }
            Entry::Occupied(_) => write_canonically(&value)?,
        }
    }
    Ok(canonical)
}

/// The canonical name a map key is written under.
pub(super) fn member_name(key: &Value<'_>) -> Result<String, RecordError> {
    let encoded =
        serde_json_canonicalizer::to_vec(&SingleMember(key)).map_err(RecordError::Encode)?;
    let probe: BTreeMap<String, bool> =
        serde_json::from_slice(&encoded).map_err(RecordError::MemberNameDecode)?;
    probe
        .into_keys()
        .next()
        .ok_or(RecordError::MemberNameMissing)
}

fn write_canonically<V: Serialize>(value: &V) -> Result<(), RecordError> {
    serde_json_canonicalizer::to_vec(value)
        .map(drop)
        .map_err(RecordError::Encode)
}

struct SingleMember<'a, 'b>(&'a Value<'b>);

impl Serialize for SingleMember<'_, '_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry(self.0, &true)?;
        map.end()
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use serde_content::{Number, Value};

    use super::{RecordError, retain_first_fields, retain_map_members};

    #[test]
    fn repeated_named_fields_retain_the_first_value() {
        let mut fields = vec![
            (Cow::Borrowed("value"), Value::Bool(true)),
            (Cow::Borrowed("value"), Value::Bool(false)),
        ];
        retain_first_fields(&mut fields).unwrap();
        assert_eq!(fields.len(), 1);
        assert!(matches!(fields[0].1, Value::Bool(true)));
    }

    #[test]
    fn a_repeated_field_with_invalid_content_is_still_refused() {
        let mut fields = vec![
            (Cow::Borrowed("value"), Value::Bool(true)),
            (Cow::Borrowed("value"), Value::Number(Number::F64(f64::NAN))),
        ];
        assert!(matches!(
            retain_first_fields(&mut fields),
            Err(RecordError::Encode(_))
        ));
    }

    #[test]
    fn canonical_member_conversion_preserves_first_equal_member_and_value_type() {
        let mut members = vec![
            (Value::Number(1.0.into()), Value::Number(u128::MAX.into())),
            (Value::String("1".into()), Value::Bool(false)),
        ];
        retain_map_members(&mut members).unwrap();
        assert_eq!(members.len(), 1);
        assert!(matches!(&members[0].0, Value::String(name) if name == "1"));
        assert!(matches!(
            members[0].1,
            Value::Number(Number::U128(u128::MAX))
        ));
    }

    #[test]
    fn unsupported_member_name_keeps_the_canonical_encoding_source() {
        use std::error::Error;

        let mut members = vec![(Value::Unit, Value::Unit)];
        let error = retain_map_members(&mut members).unwrap_err();
        assert!(matches!(error, RecordError::Encode(_)));
        assert!(error.source().unwrap().is::<serde_json::Error>());
    }
}
