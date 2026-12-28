//! Debug-bound units and declared admission requirements.

use precision_resource_bounds::{
    BoundRole, BoundUnit, ResourceBound, ResourceBoundError, ResourceBounds, ResourceRunError,
    ResourceRunOwner,
};

const DEBUG_BOUNDS: [(ResourceBound, &str, BoundUnit); 7] = [
    (
        ResourceBound::RecursionDepth,
        "recursion-depth",
        BoundUnit::Depth,
    ),
    (
        ResourceBound::DecompressedOutput,
        "decompressed-output",
        BoundUnit::Bytes,
    ),
    (
        ResourceBound::DecompressionWindow,
        "decompression-window",
        BoundUnit::Bytes,
    ),
    (ResourceBound::NameNodes, "name-nodes", BoundUnit::Entries),
    (
        ResourceBound::RenderedName,
        "rendered-name",
        BoundUnit::Bytes,
    ),
    (
        ResourceBound::ExpressionSteps,
        "expression-steps",
        BoundUnit::Steps,
    ),
    (
        ResourceBound::CompanionDepth,
        "companion-depth",
        BoundUnit::Depth,
    ),
];

#[test]
fn debug_limits_report_their_own_units_and_keep_exact_refusal_operands() {
    for (bound, name, unit) in DEBUG_BOUNDS {
        assert_eq!(bound.name(), name);
        assert_eq!(bound.unit(), unit);
        for capacity in [0, 1, 256, 257] {
            let mut bounds = ResourceBounds::default();
            bounds.set_limit(bound, capacity);
            let declarations = [(bound, BoundRole::Identity)].into_iter().collect();
            let owner = ResourceRunOwner::builder()
                .bounds(&bounds)
                .declarations(&declarations)
                .build();
            let resources = owner.resources();
            resources.check(bound, capacity).unwrap();
            assert_eq!(
                resources.check(bound, capacity + 1),
                Err(ResourceRunError::Resource(
                    ResourceBoundError::LimitReached {
                        bound,
                        limit: capacity,
                        attempted: capacity + 1,
                    }
                ))
            );
            owner.validate_publication().unwrap();
            let identity = serde_json::to_value(resources.identity_bounds()).unwrap();
            assert_eq!(identity, serde_json::json!({name: capacity.to_string()}));
        }
    }
}

#[test]
fn lifting_each_debug_limit_admits_at_least_257_units_without_numeric_truncation() {
    for (bound, _, _) in DEBUG_BOUNDS {
        for capacity in [257, u64::MAX] {
            let mut bounds = ResourceBounds::default();
            bounds.set_limit(bound, capacity);
            let declarations = [(bound, BoundRole::Identity)].into_iter().collect();
            let owner = ResourceRunOwner::builder()
                .bounds(&bounds)
                .declarations(&declarations)
                .build();
            let resources = owner.resources();
            for attempted in 0..=257 {
                resources.check(bound, attempted).unwrap();
            }
            resources.check(bound, capacity).unwrap();
            assert_eq!(bounds.limit(bound), capacity);
            owner.validate_publication().unwrap();
        }
    }
}
