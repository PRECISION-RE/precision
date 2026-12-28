use super::write_kind::WriteKind;

/// The intent of one catalogue write.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WriteIntent {
    pub(super) kind: WriteKind,
}

impl WriteIntent {
    /// A write the canonical state requires.
    pub(crate) const fn mandatory() -> Self {
        Self {
            kind: WriteKind::Mandatory,
        }
    }

    /// A write that adds or replaces output.
    pub(crate) const fn optional() -> Self {
        Self {
            kind: WriteKind::Optional,
        }
    }
}
