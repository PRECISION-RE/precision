use super::X86Register32;
use bon::Builder;
use precision_binary_model::X86SegmentRegister;

/// Full-width register write at an absolute offset within one architectural segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder)]
pub struct AbsoluteRegisterStore {
    /// Segment identity; its base address remains unresolved.
    pub segment: X86SegmentRegister,
    /// Encoded effective offset within the segment.
    pub offset: u32,
    /// General-purpose register supplying the stored value.
    pub value_register: X86Register32,
}
