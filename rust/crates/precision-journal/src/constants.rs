//! Constants of the journal: the tables of the store, their keys and the store schema version.

use precision_store::TableName;

pub use crate::derived::constants::{DERIVED_ATTESTATIONS_TABLE, DERIVED_CATALOG_TABLE};

/// Table of the journal entries, keyed by sequence number.
pub const JOURNAL_TABLE: TableName<'static> = precision_store::table_name!("journal");

/// Table of the current entity files, keyed by element: the index the entries are applied to.
pub const ENTITIES_TABLE: TableName<'static> = precision_store::table_name!("entities");

/// Current conflict review files keyed by full canonical conflict identifier text.
pub const CONFLICTS_TABLE: TableName<'static> = precision_store::table_name!("conflicts");

/// Immutable merge-review files keyed by full canonical semantic merge record identity.
pub const MERGE_REVIEWS_TABLE: TableName<'static> = precision_store::table_name!("merge-reviews");

/// Stored evidence files keyed by their address: add-only, never removed by an entry, undo or revert.
///
/// An absent table reads as empty, as every table of the store does before its first write.
pub const EVIDENCE_TABLE: TableName<'static> = precision_store::table_name!("evidence");

/// Regenerable analyzer payloads under exact canonical namespace keys.
pub const CACHE_RESULTS_TABLE: TableName<'static> =
    precision_store::table_name!("derived-cache-results");

/// Publication, write order and content digest of each result in [`CACHE_RESULTS_TABLE`].
pub const CACHE_STAMPS_TABLE: TableName<'static> =
    precision_store::table_name!("derived-cache-stamps");

/// Separates the publication identity of a stamp that does not decode from that of a readable one.
pub(crate) const DAMAGED_STAMP_DOMAIN: &[u8] = b"damaged-derived-cache-stamp";

/// Small generation-index records inspected per derived-cache maintenance read.
pub const CACHE_SCAN_PAGE_SIZE: usize = 256;

/// Table of the current project manifest, one row: the index the manifest edits are applied to.
pub const MANIFEST_TABLE: TableName<'static> = precision_store::table_name!("manifest");

/// Key of the current manifest in [`MANIFEST_TABLE`].
pub const MANIFEST_KEY: &[u8] = b"current";

/// Table of the checkpoint records, keyed by checkpoint number.
pub const CHECKPOINTS_TABLE: TableName<'static> = precision_store::table_name!("checkpoints");

/// Table of the journal's own state: schema version and watermarks.
pub const STATE_TABLE: TableName<'static> = precision_store::table_name!("state");

/// Key of the store schema version in [`STATE_TABLE`].
pub const SCHEMA_KEY: &[u8] = b"schema";

/// Key in [`STATE_TABLE`] of the sequence number up to which every entry is materialized in the tree.
pub const MATERIALIZED_KEY: &[u8] = b"materialized";

/// Key in [`STATE_TABLE`] of the sequence number up to which a recorded checkpoint covers the entries.
pub const CHECKPOINTED_KEY: &[u8] = b"checkpointed";

/// Major number of the store schema version.
pub const STORE_SCHEMA_MAJOR: u64 = 0;

/// Minor number of the store schema version.
pub const STORE_SCHEMA_MINOR: u64 = 0;

/// Patch number of the store schema version.
pub const STORE_SCHEMA_PATCH: u64 = 5;

/// Patch number of the store schema whose derived rows hold resource bounds as JSON numbers.
///
/// Its derived rows are discarded when a store of this version is upgraded.
pub const PREVIOUS_REPRESENTATION_SCHEMA_PATCH: u64 = 2;

/// Patch number of the store schema whose derived catalogue is one value of the whole catalogue.
///
/// Its derived rows are discarded when a store of this version is upgraded.
pub const SINGLE_VALUE_DERIVED_SCHEMA_PATCH: u64 = 4;

/// Patch number of the shipped schema whose entity images contain only claims.
pub const BEFORE_MERGE_EVIDENCE_SCHEMA_PATCH: u64 = 3;

/// Patch number of the historical store schema that wrote the layout control before the family layout was stamped.
///
/// This names a version that already exists: the one under which the control was written. It is not a version bump
/// and not the supported version. An admitted store at this patch is re-stamped, never discarded.
pub const CONTROL_PREDECESSOR_SCHEMA_PATCH: u64 = 4;

/// Patch number the family layout is stamped with.
///
/// A store with an admitted layout control can advance from the control predecessor without losing its rows.
pub const FAMILY_LAYOUT_SCHEMA_PATCH: u64 = STORE_SCHEMA_PATCH;

/// Most bytes of the name of a revision, as the version-control layer spells it.
pub const MAX_REVISION_NAME_BYTES: usize = 128;

/// Most journal entries one read returns.
pub const MAX_ENTRIES_PER_READ: usize = 4096;

/// Cut point: the entry is durable in the store and no file of the tree has changed yet.
#[cfg(feature = "fault-injection")]
pub const JOURNAL_COMMITTED_BEFORE_MATERIALIZATION: precision_cut_points::CutPoint =
    precision_cut_points::CutPoint::new("journal-committed-before-materialization");

/// Cut point: some files of the entry are written and others are not.
#[cfg(feature = "fault-injection")]
pub const MATERIALIZATION_PARTIAL: precision_cut_points::CutPoint =
    precision_cut_points::CutPoint::new("materialization-partial");
