//! Immutable production sources and mutable observed/confirmed ownership.

pub(super) mod attestation;
mod attestation_rows;
mod binding_integer;
mod callback_preparation;
mod candidate_catalogue;
mod candidate_items;
mod claim_source;
mod confirmed_reads;
pub(super) mod control;
mod element_source;
mod error;
pub(super) mod identity;
pub(super) mod index_key;
pub(super) mod index_key_bytes;
mod index_partition;
mod index_validation;
mod item_continuation;
mod item_indexes;
mod item_inventory;
pub(super) mod item_key;
mod item_measures;
mod item_models;
mod item_partition;
mod lifecycle_sources;
pub(super) mod location;
mod metadata;
mod metadata_binding;
mod metadata_part;
mod metadata_source;
mod namespace_candidate;
mod namespace_read;
mod namespace_removal;
mod observed_attestation;
mod observed_rows;
mod ownership;
mod pages;
mod payload_binding;
mod payload_page_request;
mod physical_changes;
mod physical_count;
mod prepared_production;
pub(super) mod production;
mod publication_attestation;
mod recipe_read;
mod release;
pub(super) mod resolve;
#[cfg(test)]
mod source_census;
mod source_key;
mod source_partition;
mod staging;
mod transition;

#[cfg(feature = "test-support")]
pub(crate) use attestation_rows::verify_attestation_rows;
pub(super) use attestation_rows::verify_attestation_rows_with_grant;
pub(crate) use candidate_catalogue::prepare_candidate_catalogue;
pub(crate) use confirmed_reads::confirmed_reads_equal;
pub(in crate::derived::storage) use index_partition::IndexPartition;
pub(crate) use lifecycle_sources::visit_namespace_lifecycle_sources;
pub(in crate::derived::storage) use metadata::{read_censused_header, read_namespace_metadata};
pub use metadata_source::NamespaceMetadataSource;
pub(crate) use metadata_source::{with_metadata_source, with_metadata_source_in};
pub(in crate::derived::storage) use namespace_candidate::NamespaceCandidate;
pub(in crate::derived::storage) use namespace_read::{
    CompactScopedOutcome, INLINE_OUTCOMES, NamespaceAssessment, NamespaceRead, ScopedOutcome,
};
pub(in crate::derived::storage) use namespace_removal::PreparedNamespaceRemoval;
pub(crate) use observed_attestation::read_observed_attestation;
pub(in crate::derived::storage) use observed_rows::ObservedRows;
pub(in crate::derived::storage) use ownership::IndexSourceVerification;
pub(in crate::derived::storage) use ownership::index_is_observed;
pub(crate) use pages::{
    PartitionWitness, claim_page_from, ordinal_page_from, visit_claim_page, visit_ordinal_page,
};
pub use payload_page_request::PayloadPageRequest;
pub(in crate::derived::storage) use physical_changes::PhysicalChanges;
pub(crate) use physical_count::ReservedProductionCount;
pub(crate) use publication_attestation::observed_attestation_matches;
pub(in crate::derived::storage) use recipe_read::visit_observed_current_recipe;
pub(in crate::derived::storage) use source_key::namespace_of_source_key;
pub(in crate::derived::storage) use transition::{NamespaceChange, PreparedNamespaceChange};

#[cfg(test)]
#[path = "../../../../../precision-claims/tests/claim_fixtures/mod.rs"]
mod claim_fixtures;
#[cfg(test)]
pub(super) mod tests;
