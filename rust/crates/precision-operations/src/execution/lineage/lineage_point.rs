use precision_journal::Sequence;

use super::edit_state::EditState;

/// Original edit and effective state after one journal entry.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub(super) struct LineagePoint {
    pub(super) original: Sequence,
    pub(super) state: EditState,
}
