use serde_content::{Number, Value};

use super::content_walk::visit_values;
use super::{IdentityNumberError, RecordError};

pub(super) fn normalize_content(value: &mut Value<'_>) -> Result<(), RecordError> {
    visit_values(value, &mut normalize_number)
}

fn normalize_number(value: &mut Value<'_>) -> Result<(), RecordError> {
    if let Value::Number(number) = value {
        match number {
            Number::F32(value) => {
                let promoted = f64::from(*value);
                require_finite(promoted)?;
                *number = Number::F64(promoted);
            }
            Number::F64(value) => require_finite(*value)?,
            Number::I8(_)
            | Number::I16(_)
            | Number::I32(_)
            | Number::I64(_)
            | Number::I128(_)
            | Number::U8(_)
            | Number::U16(_)
            | Number::U32(_)
            | Number::U64(_)
            | Number::U128(_) => {}
            _ => {
                return Err(IdentityNumberError::UnsupportedNumber {
                    number: (*number).into(),
                }
                .into());
            }
        }
    }
    Ok(())
}

fn require_finite(value: f64) -> Result<(), IdentityNumberError> {
    if value.is_nan() {
        Err(IdentityNumberError::NotANumber)
    } else if value == f64::INFINITY {
        Err(IdentityNumberError::PositiveInfinity)
    } else if value == f64::NEG_INFINITY {
        Err(IdentityNumberError::NegativeInfinity)
    } else {
        Ok(())
    }
}
