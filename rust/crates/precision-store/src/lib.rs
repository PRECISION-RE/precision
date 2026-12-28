//! The store interface: transactional tables opened by exactly one writer, snapshot readers and the
//! durability contract.
//!
//! # Contract
//!
//! - A store is opened by one process at a time; a second open fails with [`OpenError::AlreadyOpen`], the
//!   typed outcome that makes a direct command become a client of the running daemon.
//! - A reader sees one snapshot and never blocks the writer.
//! - A writer applies its changes atomically at [`StoreWriter::commit`] and durably when the commit returns.
//! - An engine commit failure may have become durable.
//!   Further writes return [`StoreError::ReopenRequired`] until the store is reopened.
//! - A poisoned entrance or incomplete reservation rolls back before engine commit.

#![forbid(unsafe_code)]

mod engine;
mod entry;
mod error;
mod read;
mod table;
mod write;

pub use engine::{SharedStore, Store};
pub use entry::KeyValue;
pub use error::{BackendError, CommitError, OpenError, StoreError};
pub use read::{
    CommittedSnapshot, EntryVisitor, PrefixSuccessorQuery, SnapshotEntries, SnapshotEntryQuery,
    SnapshotKeySource, SnapshotRange, SnapshotRanges, SnapshotRowShape, SnapshotValues, StoreRead,
    TableInspection, TableKind, TableMetadata, TableMetadataSource, TableMetadataVisitor,
    VisitOutcome,
};
pub use table::{TableName, TableNameError};
pub use write::{ReserveError, ReservedFill, ReservedFillError, StoreWriter};
