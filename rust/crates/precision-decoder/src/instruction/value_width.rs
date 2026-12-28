/// Bytes of a value that an instruction extends with zeros to a full register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ValueWidth {
    /// One byte.
    Byte,
    /// Two bytes.
    Word,
    /// Four bytes, the whole register.
    Double,
}

impl ValueWidth {
    /// Count of the bytes.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
            Self::Double => 4,
        }
    }

    /// Count of the values these bytes can hold.
    #[must_use]
    pub const fn value_count(self) -> u64 {
        1 << (self.bytes() * u8::BITS)
    }
}
