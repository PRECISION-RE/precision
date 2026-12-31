//! The version-control interface: declared capabilities, the checkpoint protocol in steps, the status of the
//! project tree, the history with the attribution parsed from the trailers, and the implementation that stands
//! for a project whose user turned versioning off.
//!
//! Push and fetch are declared capabilities no implementation provides yet, and there is no merge operation: a
//! merge is made by the user's git through the semantic merge driver registered in the repository, whose
//! merge function lives in the project format crate.

#![forbid(unsafe_code)]

mod checkpoint;
pub mod constants;
mod disabled;
mod engine;
mod error;
mod history;
mod identity;
mod merge_driver;
mod revision;
mod status;
mod support;
mod trailers;

pub use checkpoint::{
    CheckpointFile, CheckpointRequest, JournalSpan, JournalSpanError, WrittenCheckpoint,
};
pub use disabled::DisabledVersionControl;
pub use engine::VersionControl;
pub use error::VersionControlError;
pub use history::{CommitMetadata, CommitSummary, HistoricalProjectFile, ProjectTreeWalk};
pub use identity::{CommitIdentity, CommitIdentityError, CommitSignature, CommitTime};
pub use merge_driver::MergeDriverRegistration;
pub use revision::{RevisionId, RevisionIdError};
pub use status::{GitOperation, TrackedPath, TreeStatus};
pub use support::{Capabilities, Capability};
pub use trailers::PrecisionTrailers;
