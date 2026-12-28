use super::NativeResourceMapping;
use precision_resource_bounds::{
    BoundDeclarations, BoundRole, ResourceBound, ResourceBounds, ResourceRunOwner,
};

#[test]
fn producing_evidence_contains_only_consumed_whole_run_limits_with_exact_capacities() {
    let configured = ResourceBounds::builder()
        .declared_structure_size_bytes(4)
        .input_size_bytes(8)
        .project_record_size_bytes(u64::MAX)
        .build();
    let mut declarations = BoundDeclarations::default();
    declarations.declare(ResourceBound::DeclaredStructureSize, BoundRole::Identity);
    declarations.declare(ResourceBound::InputSize, BoundRole::Attestation);
    declarations.declare(ResourceBound::ProjectRecordSize, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(&configured)
        .declarations(&declarations)
        .build();
    owner
        .resources()
        .check(ResourceBound::ProjectRecordSize, 0)
        .unwrap();
    let projected = NativeResourceMapping::attestation(&owner.attestation().unwrap());
    precision_fixtures::survives(&projected);
    assert_eq!(projected.bounds.len(), 1);
    assert_eq!(projected.bounds[0].name, "project-record-size");
    assert_eq!(projected.bounds[0].unit, "bytes");
    assert_eq!(projected.bounds[0].limit, u64::MAX);
    assert_eq!(owner.resources().identity_bounds().iter().count(), 1);
}
