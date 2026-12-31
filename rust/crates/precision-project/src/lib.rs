//! The project coordinator.
//!
//! A project keeps its journal, its canonical tree and its version control in line. Opening it yields the
//! single-writer outcome as a value, and recovers across the three parts before any client is admitted: the
//! journal replays what a crash left pending, a half-done checkpoint is finished or dropped from what the branch
//! tip shows, and changes made to the tree outside the project are imported as one attributed entry. The
//! checkpoint policy decides when the entries become a commit.

#![forbid(unsafe_code)]

#[macro_use]
mod macros;

mod checkpointing;
pub mod constants;
mod coordinator;
#[cfg(feature = "fault-injection")]
mod cut_points;
mod error;
mod open;
mod scheduling;

pub use checkpointing::{CheckpointOutcome, CheckpointRun, RecordedCheckpoint};
pub use coordinator::{FileRecovery, Project};
#[cfg(feature = "fault-injection")]
pub use cut_points::{CUT_POINT_NAMES, named_cut_point};
pub use error::ProjectError;
pub use open::{
    CheckpointRecovery, MergeDriverOutcome, MergeDriverRegistrationFailure, OpenAttempt,
    OpenAuthority, OpenOptions, OpenOutcome, OpenReport, PreparedProjectIsolations, RefusedStore,
    RejectedNote, ReviewEvidenceIssue, check_store_layout, lift_store_layout, lift_store_layout_on,
};
pub use precision_clock::{Clock, SystemClock};
pub use precision_journal::{DivergedFile, DivergenceChoice, PendingDivergence, Sequence};
pub use scheduling::{CheckpointPolicy, CheckpointReason};
