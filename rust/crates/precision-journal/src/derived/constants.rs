use precision_store::TableName;

/// Catalog root row of the first family generation: incarnation, revision, namespace count and cumulative bytes.
pub const DERIVED_CATALOG_TABLE: TableName<'static> =
    precision_store::table_name!("derived-catalog-g1");
/// Producing whole-run capacities of the first family generation, keyed by the complete binary namespace digest.
pub const DERIVED_ATTESTATIONS_TABLE: TableName<'static> =
    precision_store::table_name!("derived-attestations-g1");

/// Catalog root table of the delivered monolithic shape and of the row shape; purged by the predecessor migration.
pub(crate) const LEGACY_DERIVED_CATALOG_TABLE: TableName<'static> =
    precision_store::table_name!("derived-catalog");
/// Namespace header table of the row shape, the one derived table of the legacy row layout.
pub(crate) const LEGACY_DERIVED_NAMESPACES_TABLE: TableName<'static> =
    precision_store::table_name!("derived-namespaces");
/// Item table of the row shape.
pub(crate) const LEGACY_DERIVED_ITEMS_TABLE: TableName<'static> =
    precision_store::table_name!("derived-items");
/// Owners table of the row shape.
pub(crate) const LEGACY_DERIVED_OWNERS_TABLE: TableName<'static> =
    precision_store::table_name!("derived-owners");
/// Elements table of the row shape.
pub(crate) const LEGACY_DERIVED_ELEMENTS_TABLE: TableName<'static> =
    precision_store::table_name!("derived-elements");
/// Attestations table of the delivered monolithic shape and of the row shape.
pub(crate) const LEGACY_DERIVED_ATTESTATIONS_TABLE: TableName<'static> =
    precision_store::table_name!("derived-attestations");

/// Complete catalog root key.
pub(crate) const DERIVED_CATALOG_KEY: &[u8] = b"current";
/// Initialized-catalog marker in journal state.
pub(crate) const DERIVED_INITIALIZED_KEY: &[u8] = b"derived-initialized";
/// Exact persisted initialized-catalog marker.
pub(crate) const DERIVED_INITIALIZED_VALUE: &[u8] = b"initialized";
/// Complete system-issued incarnation bytes.
pub(crate) const INCARNATION_BYTES: usize = 32;
/// Domain of the semantic namespace digest, disjoint from the exact namespace digests of the earlier store.
/// Domain of the realisation digest, disjoint from every semantic namespace digest.
pub(crate) const REALISATION_DIGEST_DOMAIN: &str = "precision.derived.realisation-digest.v1";
pub(crate) const SEMANTIC_NAMESPACE_DOMAIN: &str = "precision.derived.semantic-namespace.v1";
