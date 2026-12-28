//! Resource metadata and generated registry compatibility with the complete configuration catalog.

use precision_resource_bounds::{
    BoundDeclarations, BoundRole, EnumCount as _, IntoEnumIterator as _, ResourceBound,
    ResourceBounds, ResourceRunOwner,
};

#[test]
fn the_derived_cache_keeps_several_reports_of_a_large_target_by_default() {
    let kept = ResourceBounds::default().limit(ResourceBound::DerivedCacheSize);

    assert_eq!(kept, 256 * 1024 * 1024);
}

#[test]
fn generated_registry_and_metadata_preserve_the_full_configuration_catalog() {
    let expected = [
        (ResourceBound::ApiRequestSize, "api_request_size_bytes"),
        (ResourceBound::ApiResponseSize, "api_response_size_bytes"),
        (ResourceBound::ApiDecodeMemory, "api_decode_memory_bytes"),
        (ResourceBound::InputSize, "input_size_bytes"),
        (
            ResourceBound::DeclaredStructureSize,
            "declared_structure_size_bytes",
        ),
        (ResourceBound::EntryCount, "entry_count"),
        (ResourceBound::PassMemory, "pass_memory_bytes"),
        (ResourceBound::QueueLength, "queue_length"),
        (ResourceBound::PassTimeBudget, "pass_time_budget_ms"),
        (ResourceBound::ProjectFileSize, "project_file_size_bytes"),
        (
            ResourceBound::ProjectRecordSize,
            "project_record_size_bytes",
        ),
        (ResourceBound::ProjectRecordCount, "project_record_count"),
        (ResourceBound::DerivedCacheSize, "derived_cache_size_bytes"),
        (ResourceBound::DerivedCacheCount, "derived_cache_count"),
        (ResourceBound::RecursionDepth, "recursion_depth"),
        (
            ResourceBound::DecompressedOutput,
            "decompressed_output_bytes",
        ),
        (
            ResourceBound::DecompressionWindow,
            "decompression_window_bytes",
        ),
        (ResourceBound::NameNodes, "name_nodes"),
        (ResourceBound::RenderedName, "rendered_name_bytes"),
        (ResourceBound::ExpressionSteps, "expression_steps"),
        (ResourceBound::CompanionDepth, "companion_depth"),
        (ResourceBound::PageEntries, "page_entries"),
        (ResourceBound::QueryPatternSize, "query_pattern_size_bytes"),
        (
            ResourceBound::QueryPatternCache,
            "query_pattern_cache_bytes",
        ),
        (ResourceBound::QueryReports, "query_reports"),
        (
            ResourceBound::QueryReportMemory,
            "query_report_memory_bytes",
        ),
        (ResourceBound::FunctionSearch, "function_search_steps"),
        (
            ResourceBound::FunctionSearchRounds,
            "function_search_rounds",
        ),
    ];
    assert_eq!(ResourceBound::COUNT, expected.len());
    assert_eq!(
        ResourceBound::iter().collect::<Vec<_>>(),
        expected.map(|(bound, _)| bound)
    );
    let bounds = ResourceBounds::default();
    let declarations: BoundDeclarations = ResourceBound::iter()
        .map(|bound| (bound, BoundRole::Identity))
        .collect();
    let owner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let wire = serde_json::to_value(owner.resources().identity_bounds()).unwrap();
    let members = wire.as_object().unwrap();
    assert_eq!(members.len(), expected.len());
    for (bound, catalog) in expected {
        let metadata = bound.metadata();
        assert_eq!(metadata.catalog_name(), catalog);
        assert_eq!(metadata.name(), bound.name());
        assert_eq!(metadata.unit(), bound.unit());
        assert_eq!(metadata.default_limit(), bounds.limit(bound));
        assert_eq!(
            members.get(metadata.name()).unwrap(),
            &serde_json::Value::String(metadata.default_limit().to_string())
        );
        assert!(!metadata.description().is_empty(), "{bound} has no help");
    }
    assert_eq!(
        const { ResourceBound::InputSize.metadata().name() },
        "input-size"
    );
}

#[test]
fn serialized_bound_names_are_owned_by_the_same_metadata_as_configuration() {
    for bound in ResourceBound::iter() {
        let wire = serde_json::to_value(bound).unwrap();
        assert_eq!(wire, serde_json::Value::String(bound.name().to_owned()));
        assert_eq!(
            serde_json::from_value::<ResourceBound>(wire).unwrap(),
            bound
        );
    }
    for invalid in [
        serde_json::json!("input_size_bytes"),
        serde_json::json!("unregistered"),
        serde_json::json!(0),
    ] {
        assert!(serde_json::from_value::<ResourceBound>(invalid).is_err());
    }
}
