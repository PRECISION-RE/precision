#[derive(Debug, Clone, Copy)]
#[repr(u8)]
pub(super) enum ContainerState {
    ArrayFirst,
    ArrayValue,
    ArrayComma,
    ObjectFirst,
    ObjectKey,
    ObjectColon,
    ObjectValue,
    ObjectComma,
}

impl ContainerState {
    pub(super) const MASK: u8 = 0b111;

    pub(super) const fn packed(self) -> u8 {
        self as u8
    }

    pub(super) const fn from_packed(bits: u8) -> Self {
        match bits & Self::MASK {
            0 => Self::ArrayFirst,
            1 => Self::ArrayValue,
            2 => Self::ArrayComma,
            3 => Self::ObjectFirst,
            4 => Self::ObjectKey,
            5 => Self::ObjectColon,
            6 => Self::ObjectValue,
            _ => Self::ObjectComma,
        }
    }
}
