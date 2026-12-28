use super::{WireObject, WireSequence, WireText};

/// Scalar or borrowed structural node of an immutable declared model.
#[derive(Debug, Clone, Copy)]
pub enum WireNode<'a> {
    /// JSON null.
    Null,
    /// Boolean value.
    Boolean(bool),
    /// Signed integer from a source no wider than 64 bits.
    Signed(i64),
    /// Unsigned integer from a source no wider than 64 bits.
    Unsigned(u64),
    /// Native signed 128-bit source, distinct from narrower integer spelling.
    Signed128(i128),
    /// Native unsigned 128-bit source, distinct from narrower integer spelling.
    Unsigned128(u128),
    /// Binary32 value, preserving its source precision.
    Float32(f32),
    /// Binary64 value.
    Float64(f64),
    /// Borrowed decoded text.
    Text(WireText<'a>),
    /// Replayable element sequence.
    Sequence(&'a dyn WireSequence),
    /// Replayable object members.
    Object(&'a dyn WireObject),
}

impl super::WireValue for WireNode<'_> {
    fn visit_root(&self, visitor: &mut super::NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        visitor(*self)
    }
}
