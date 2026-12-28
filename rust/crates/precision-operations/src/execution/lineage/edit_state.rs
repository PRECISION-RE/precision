/// Effective state of one original edit in its immutable revert lineage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EditState {
    Active,
    Undone,
}

impl EditState {
    pub(super) const fn inverse(self) -> Self {
        match self {
            Self::Active => Self::Undone,
            Self::Undone => Self::Active,
        }
    }
}
