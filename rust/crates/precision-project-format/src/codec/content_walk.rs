use serde_content::{Data, Value};

use super::RecordError;

/// Applies `visit` to every value of the tree, children before their parent.
pub(super) fn visit_values<'a>(
    value: &mut Value<'a>,
    visit: &mut impl FnMut(&mut Value<'a>) -> Result<(), RecordError>,
) -> Result<(), RecordError> {
    match value {
        Value::Seq(values) | Value::Tuple(values) => {
            for value in values {
                visit_values(value, visit)?;
            }
        }
        Value::Map(members) => {
            for (key, value) in members {
                visit_values(key, visit)?;
                visit_values(value, visit)?;
            }
        }
        Value::Option(Some(value)) => visit_values(value, visit)?,
        Value::Struct(value) => visit_fields(&mut value.data, visit)?,
        Value::Enum(value) => visit_fields(&mut value.data, visit)?,
        Value::Unit
        | Value::Bool(_)
        | Value::Char(_)
        | Value::String(_)
        | Value::Bytes(_)
        | Value::Number(_)
        | Value::Option(None) => {}
    }
    visit(value)
}

fn visit_fields<'a>(
    fields: &mut Data<'a>,
    visit: &mut impl FnMut(&mut Value<'a>) -> Result<(), RecordError>,
) -> Result<(), RecordError> {
    match fields {
        Data::Unit => {}
        Data::NewType { value } => visit_values(value, visit)?,
        Data::Tuple { values } => {
            for value in values {
                visit_values(value, visit)?;
            }
        }
        Data::Struct { fields } => {
            for (_, value) in fields {
                visit_values(value, visit)?;
            }
        }
    }
    Ok(())
}
