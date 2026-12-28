/// Which version a user keeps of the files of a pending entry that another program changed.
///
/// Neither choice loses a version: the one not chosen stays beside its name, or in the history of the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DivergenceChoice {
    /// Each changed file stays as it is, and becomes a change of its own after the entry.
    ///
    /// The content of the entry stays in the history of the journal.
    KeepTree,
    /// The entry is written, and each version it replaces is kept beside its name.
    KeepRecorded,
}
