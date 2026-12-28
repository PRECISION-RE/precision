mod constraint_evidence_domain;
mod constraint_support_claims;
mod constraint_type_pairs;
mod constraint_witness_candidates;
mod constraint_witness_wire;
mod data_type_evidence_domain;
mod effective_type_properties;
mod effective_type_property;
mod integer_check_candidates;
mod prototype_evidence_domain;
mod scoped_constrained_widths;
mod scoped_constraint_comparisons;
mod scoped_constraint_definitions;
mod scoped_constraint_evidence;
mod scoped_constraint_participants;
mod scoped_constraint_witness_sequence;
mod scoped_constraint_witnesses;
mod scoped_data_type_conflict;
mod scoped_data_type_evidence_supports;
mod scoped_data_type_resolution;
mod scoped_integer_checks;
mod scoped_original_type_definition;
mod scoped_original_type_definitions;
mod scoped_prototype_conflict;
mod scoped_prototype_evidence_supports;
mod scoped_prototype_resolution;
mod scoped_type_graph;
mod scoped_type_property;
mod type_comparison_candidates;
mod type_context;
mod type_property_groups;
mod type_resolver;

pub(super) use scoped_constrained_widths::ScopedConstrainedWidths;
pub(super) use scoped_constraint_comparisons::ScopedConstraintComparisons;
pub(super) use scoped_constraint_definitions::ScopedConstraintDefinitions;
pub(super) use scoped_constraint_participants::ScopedConstraintParticipants;
pub(super) use scoped_data_type_conflict::ScopedDataTypeConflict;
pub(super) use scoped_data_type_evidence_supports::ScopedDataTypeEvidenceSupports;
pub(super) use scoped_data_type_resolution::ScopedDataTypeResolution;
pub(super) use scoped_integer_checks::ScopedIntegerChecks;
pub(super) use scoped_original_type_definition::ScopedOriginalTypeDefinition;
pub(super) use scoped_original_type_definitions::ScopedOriginalTypeDefinitions;
pub(super) use scoped_prototype_conflict::ScopedPrototypeConflict;
pub(super) use scoped_prototype_evidence_supports::ScopedPrototypeEvidenceSupports;
pub(super) use scoped_prototype_resolution::ScopedPrototypeResolution;
pub(super) use scoped_type_graph::ScopedTypeGraph;
pub(super) use scoped_type_property::ScopedTypeProperty;
pub(super) use type_context::TypeContext;
pub(super) use type_resolver::{
    checked_constrained_data_type, checked_constrained_prototype, checked_constrained_size,
    checked_original_prototype, checked_original_shape, checked_original_size, resolve_data_type,
    resolve_prototype,
};
mod prototype_consistency;
mod prototype_property_support;
pub(super) use prototype_consistency::prototype_conflicts;
pub use prototype_property_support::PrototypePropertySupport;
