//! What a guarded change did with a file of the tree.

use std::path::PathBuf;

/// What [`change_file_over`](super::change_file_over) did with a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileChange {
    /// The file was replaced, created or removed.
    Made,
    /// The file already held what the change writes, and was left alone.
    Unneeded,
    /// The name holds content that the caller does not accept to lose, and holds it still or again.
    ///
    /// The content is carried, `None` for a file that does not exist.
    Refused(Option<Vec<u8>>),
    /// The reviewed file was replaced or removed and retained for the user.
    Preserved {
        /// Where the reviewed file is kept.
        kept: PathBuf,
    },
    /// Another program changed the name while the change took the place of its file.
    ///
    /// The name holds one version and `kept` another: both stay.
    SetAside {
        /// Where the version that no longer has the name is.
        kept: PathBuf,
    },
}
