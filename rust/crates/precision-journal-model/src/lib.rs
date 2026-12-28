//! Neutral identities shared by canonical history, derived snapshots and review evidence.

#![forbid(unsafe_code)]

mod revision;

pub use revision::{
    AnalysisRevision, AnalysisRevisionMemberError, AnalysisRevisionSourceError, Sequence,
};
