//! The store interface over redb 4.3.0.
//!
//! Commits are `Durability::Immediate` with quick repair and two-phase commit on, so a returned commit is on the
//! disk and a crash is repaired at the next open almost instantly. A commit that fails is treated as possibly
//! durable: the store refuses further writes until it is opened again.
//!
//! With the `fault-injection` feature the crate adds a storage backend that simulates a power cut: it drops every
//! write after the last sync, or keeps an arbitrary part of them, as a disk may.

#![forbid(unsafe_code)]

mod access;
mod reader;
mod store;
mod writer;

#[cfg(feature = "fault-injection")]
mod power_cut;

pub use reader::RedbReader;
pub use store::RedbStore;
pub use writer::RedbWriter;

#[cfg(feature = "fault-injection")]
pub use power_cut::{PowerCutBackend, PowerCutDisk, SurvivalPolicy};
