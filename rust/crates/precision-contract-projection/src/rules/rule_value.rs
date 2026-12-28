use std::cmp::Ordering;

/// The value a validation rule carries.
#[derive(Debug, Clone, PartialEq)]
pub enum RuleValue {
    /// A boolean.
    Bool(bool),
    /// A signed integer.
    Signed(i64),
    /// An unsigned integer.
    Unsigned(u64),
    /// A floating-point number.
    Float(f64),
    /// A text.
    Text(String),
    /// Bytes.
    Bytes(Vec<u8>),
    /// The name of a value of an enum.
    EnumName(String),
    /// Several values.
    List(Vec<RuleValue>),
    /// A structured value the model does not interpret, such as a duration or a custom expression.
    Opaque,
}

impl RuleValue {
    /// The value as an unsigned integer, when it is a non-negative integer.
    #[must_use]
    pub fn as_unsigned(&self) -> Option<u64> {
        match self {
            Self::Unsigned(value) => Some(*value),
            Self::Signed(value) => u64::try_from(*value).ok(),
            _ => None,
        }
    }

    /// The value as a text, when it is one.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The order of this value and `other` when both are numbers, `None` when either is not.
    ///
    /// Integers are compared as integers, so values above 2^53 keep their order; any comparison with a
    /// floating-point value is made as floating-point numbers.
    #[must_use]
    pub fn compare_number(&self, other: &Self) -> Option<Ordering> {
        match (self.as_integer(), other.as_integer()) {
            (Some(left), Some(right)) => Some(left.cmp(&right)),
            _ => self.as_float()?.partial_cmp(&other.as_float()?),
        }
    }

    fn as_integer(&self) -> Option<i128> {
        match self {
            Self::Unsigned(number) => Some(i128::from(*number)),
            Self::Signed(number) => Some(i128::from(*number)),
            _ => None,
        }
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "a bound beyond 2^53 compared as a float only loses the order of neighbours"
    )]
    fn as_float(&self) -> Option<f64> {
        match self {
            Self::Float(number) => Some(*number),
            Self::Unsigned(number) => Some(*number as f64),
            Self::Signed(number) => Some(*number as f64),
            _ => None,
        }
    }

    /// The value as plain text, for a description of the rule it belongs to.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::Signed(value) => value.to_string(),
            Self::Unsigned(value) => value.to_string(),
            Self::Float(value) => value.to_string(),
            Self::Text(text) => format!("{text:?}"),
            Self::Bytes(bytes) => format!("{} bytes", bytes.len()),
            Self::EnumName(name) => name.clone(),
            Self::List(items) => {
                let items: Vec<String> = items.iter().map(Self::describe).collect();
                format!("[{}]", items.join(", "))
            }
            Self::Opaque => "a structured value".to_owned(),
        }
    }
}
