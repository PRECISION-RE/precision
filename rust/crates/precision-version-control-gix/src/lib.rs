//! The version-control interface over gix.
//!
//! A checkpoint is written in the order that survives a crash, because gix calls no fsync: the connector writes
//! the blobs, trees and commit, flushes every object it wrote, checks that everything the commit reaches is
//! there, and only then moves the branch and flushes the reference, its log and the index. It runs the commit
//! hooks gix does not run, signs through the user's configuration, and sets up the repository with the
//! attributes and the merge driver of the project tree.

#![forbid(unsafe_code)]

#[macro_use]
mod macros;

mod checkpoint;
pub mod constants;
mod engine;
mod history_evaluation;
mod hooks;
mod project_tree;
mod repository;
mod tracked;

pub use repository::{GixVersionControl, RepositorySetup};
