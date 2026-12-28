//! Executed compiled build-instance ownership shared with the workspace packager.

#![forbid(unsafe_code)]

/// Compiled provenance and host transaction protocol constants.
pub mod constants;
mod identity;

pub use identity::{
    BuildIdentity, BuildInstance, BuildInstanceParseError, BuildProvenance, BuildTarget,
    BuildTargetKind, ProvenanceRefusal,
};
