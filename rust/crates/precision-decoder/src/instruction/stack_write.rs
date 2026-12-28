use bon::Builder;
use precision_binary_model::X86Register32;

/// Write to memory at a fixed distance from the stack pointer or from the frame register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder)]
pub struct StackWrite {
    /// Stack pointer or frame register.
    pub base: X86Register32,
    /// Signed byte distance from the base.
    pub displacement: i32,
    /// Count of the written bytes.
    pub bytes: u32,
    /// Register stored whole and unchanged, absent for any other value.
    pub stored: Option<X86Register32>,
}
