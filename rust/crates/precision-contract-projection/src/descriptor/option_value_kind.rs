use buffa_descriptor::reflect::ValueRef;

/// Runtime kind of a reflected contract option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionValueKind {
    /// Boolean.
    Bool,
    /// Signed 32-bit integer.
    I32,
    /// Signed 64-bit integer.
    I64,
    /// Unsigned 32-bit integer.
    U32,
    /// Unsigned 64-bit integer.
    U64,
    /// Binary32 float.
    F32,
    /// Binary64 float.
    F64,
    /// Text.
    String,
    /// Byte sequence.
    Bytes,
    /// Enumeration number.
    EnumNumber,
    /// Nested message.
    Message,
    /// Repeated values.
    List,
    /// Keyed values.
    Map,
}

impl From<&ValueRef<'_>> for OptionValueKind {
    fn from(value: &ValueRef<'_>) -> Self {
        match value {
            ValueRef::Bool(_) => Self::Bool,
            ValueRef::I32(_) => Self::I32,
            ValueRef::I64(_) => Self::I64,
            ValueRef::U32(_) => Self::U32,
            ValueRef::U64(_) => Self::U64,
            ValueRef::F32(_) => Self::F32,
            ValueRef::F64(_) => Self::F64,
            ValueRef::String(_) => Self::String,
            ValueRef::Bytes(_) => Self::Bytes,
            ValueRef::EnumNumber(_) => Self::EnumNumber,
            ValueRef::Message(_) => Self::Message,
            ValueRef::List(_) => Self::List,
            ValueRef::Map(_) => Self::Map,
        }
    }
}
