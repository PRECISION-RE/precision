mod accounting;
mod attestations;
mod catalog_initialization;
mod catalog_namespace;
mod cause_admission;
mod checked_checkpoint;
mod closure;
mod components;
pub(crate) mod constants;
mod dependency_graph;
mod derived_catalog;
mod derived_namespace;
mod drift;
mod error;
pub(crate) use error::shared_allocation_size;
mod evidence_memo;
mod family_tables;
mod isolation_buffer;
mod isolation_items;
pub(crate) use isolation_buffer::IsolationBuffer;
pub(crate) use isolation_items::IsolationItems;
mod namespace_planning_facts;
mod namespace_source;
mod namespace_state;
mod observations;
mod part;
mod part_plan;
mod pass_memory;
mod producer_capability;
mod publication_outcome;
mod publication_resources;
mod read_dependency;
mod recipe;
mod retention_measure;
mod retention_step;
mod scoped_family_tables;
mod storage;
mod stored_reads;
mod usage;
pub(crate) mod view_identity;
pub(crate) use storage::keys::prefix_end;
pub(crate) use storage::traversal::TRAVERSAL_PAGE_BYTES;
pub(crate) use storage::{
    ActiveFamilies, FamilyDirectory, advance_generation, baseline_is_lost, isolate_generations,
    record_discarded_baselines, review_routes, scan_family_faults, scan_namespace_faults,
    tables_of,
};
pub use storage::{
    DiscardedBaselines, FamilyFault, FamilyFaultSite, FamilyIsolation, GenerationAdvance,
    IsolationCause, IsolationReport, NamespaceFencing, NamespaceUnverified, UnverifiedFigure,
    UnverifiedOperation,
};

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use storage::all_kinds_candidate;
#[cfg(test)]
pub(crate) use tests::support::{
    pending_header_catalogue as test_pending_header_catalogue, project as test_project,
};

pub(crate) use attestations::read_attestation_of;
#[cfg(feature = "test-support")]
pub(crate) use attestations::read_attestations;
pub(crate) use catalog_initialization::CatalogInitialization;
pub use catalog_namespace::CatalogNamespace;
pub(crate) use cause_admission::admit_cause;
pub(crate) use checked_checkpoint::{checked_checkpoint, projection_entry, refused_inspection};
pub(crate) use closure::exclude_changed;
pub(crate) use components::{dependency_order, exclude_unjustified_cycles};
pub(crate) use constants::*;
pub use derived_catalog::DerivedCatalog;
pub use derived_namespace::DerivedNamespace;
pub(crate) use family_tables::FamilyTables;
pub(crate) use part::Part;
pub(crate) use part_plan::{PlanParts, canonical_parts, confirmed_parts, header_only_parts};
pub(crate) use scoped_family_tables::{ScopedFamilyTable, ScopedFamilyTables};

pub(crate) use drift::drift_cause;
pub use error::{
    CatalogFigure, CatalogRefusal, DerivedAttestationError, DerivedError, DerivedOutputError,
    PendingCause, RetentionLimit, StoredClaimIdentityFailure, StoredClaimShapeFailure,
    StoredModelRefusal, StoredRowCause,
};
pub(crate) use evidence_memo::NamespaceEvidenceMemo;
pub(crate) use namespace_planning_facts::NamespacePlanningFacts;
pub use namespace_source::NamespaceSource;
pub use namespace_state::NamespaceState;
pub(crate) use observations::{current_claims, observe, observe_checked, owners, resolve_catalog};
#[cfg(test)]
pub(crate) use pass_memory::namespace_memory;
pub(crate) use pass_memory::{charge_publication, parts_memory};
pub use precision_journal_model::AnalysisRevision;
pub use producer_capability::ProducerCapability;
pub use publication_outcome::PublicationOutcome;
pub use publication_resources::PublicationResources;
pub use recipe::{DerivedRecipe, RecipeSource};
pub(crate) use recipe::{ProviderRealisation, ProviderSemantics, Realisation, SemanticRecipe};
pub use retention_measure::RetentionHold;
pub(crate) use retention_measure::{
    admitted_measure, exceeded_limit, hold_for_header, hold_of, measure_in,
};
pub(crate) use retention_step::hold_over_bound;
pub(crate) use storage::CatalogRead;
pub(crate) use storage::hash_value_checked;
#[cfg(feature = "test-support")]
pub(crate) use storage::read_catalog_with_identity;
pub(crate) use storage::with_metadata_source;
pub(crate) use storage::{
    CatalogWrite, NamespaceHeader, OpeningOutcomes, RowKind, SoleMetadata, WriteIntent,
    admit_catalog, advance, header_page, initialize_catalog, owner_page,
    prepare_candidate_catalogue, read_catalog_identity, read_catalog_if_initialized,
    read_catalog_stamp, read_catalog_view, read_catalog_view_in, read_claims, read_element_claims,
    read_observations, read_opening_outcomes, read_owners, read_qualification,
    visit_selected_current_recipes, with_catalog_changes, with_catalog_changes_in,
};
pub(crate) use storage::{
    CensusBudget, CensusCharges, catalog_projection, checked_emission_failure,
};
pub use storage::{NamespaceMetadataSource, PayloadPageRequest};
pub(crate) use storage::{
    PartitionWitness, claim_page_from, observed_attestation_matches, ordinal_page_from,
    visit_claim_page, visit_ordinal_page,
};
pub use storage::{StoredAttestationSyntax, StoredControlSyntax};
pub(crate) use stored_reads::stored_reads_equal;
pub use usage::CatalogUsage;
pub(crate) use usage::{
    Totals, admit_growth, family_row_bytes, measure, physical_measures, recounted_totals,
};
