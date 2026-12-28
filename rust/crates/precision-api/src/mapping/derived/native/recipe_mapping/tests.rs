use super::NativeRecipeMapping;
use precision_binary_model::{ImageStage, InputIdentity, VirtualAddress};
use precision_claims::{
    AnalysisRequest, FactKind, OutputScope, Producer, ProducerName, ProducerVersion,
};
use precision_fixtures::survives;
use precision_journal::{CacheConfiguration, CacheIdentity, DerivedRecipe};
use precision_reproducibility::{
    ArtifactIdentity, FrozenInputIdentity, ProviderConfiguration, ProviderDescriptor, ProviderName,
    ProviderVersion,
};
use precision_resource_bounds::{
    BoundDeclarations, BoundRole, IntoEnumIterator as _, ResourceBound, ResourceBounds,
    ResourceRunOwner,
};
use precision_types::TypeId;
use protovalidate_buffa::Validate;
use serde_json::{Value, json};

mod scopes;

#[derive(Debug, precision_wire_model_derive::WireModel)]
#[wire(view = DistinctCountsView)]
struct DistinctCounts {
    claims: u64,
    reads: u64,
    references: u64,
    return_reads: u64,
    return_queries: u64,
    refusals: u64,
}

#[derive(Debug, precision_wire_model_derive::WireModel)]
#[wire(view = DistinctProductionView)]
struct DistinctProduction<'a> {
    recipe: &'a DerivedRecipe,
    read_revision: Option<precision_journal::AnalysisRevision>,
    mapping: Option<InputIdentity>,
    bytes: u64,
    memory: u64,
    counts: DistinctCounts,
    content_digest: InputIdentity,
}

fn provider(name: &str) -> ProviderDescriptor {
    ProviderDescriptor::builder()
        .name(ProviderName::new(name).unwrap())
        .version(ProviderVersion::new(format!("{name}+version")).unwrap())
        .artifact(ArtifactIdentity::new(format!("{name}+artifact")).unwrap())
        .configuration(ProviderConfiguration::of_configuration(name.as_bytes()))
        .frozen_inputs(vec![
            FrozenInputIdentity::of_content(format!("{name}+second").as_bytes()),
            FrozenInputIdentity::of_content(format!("{name}+first").as_bytes()),
        ])
        .build()
}

fn expected_provider(name: &str) -> Value {
    json!({
        "name":name,
        "version":format!("{name}+version"),
        "artifact":format!("{name}+artifact"),
        "configuration":InputIdentity::of_content(name.as_bytes()).to_string(),
        "frozenInputs":[
            InputIdentity::of_content(format!("{name}+second").as_bytes()).to_string(),
            InputIdentity::of_content(format!("{name}+first").as_bytes()).to_string()
        ]
    })
}

fn distinct_identity_limits() -> precision_resource_bounds::IdentityBounds {
    let configured = ResourceBounds::builder()
        .api_request_size_bytes(0)
        .api_response_size_bytes(1)
        .api_decode_memory_bytes(2)
        .input_size_bytes(3)
        .declared_structure_size_bytes(4)
        .entry_count(5)
        .pass_memory_bytes(6)
        .queue_length(7)
        .pass_time_budget_ms(8)
        .project_file_size_bytes(9)
        .project_record_size_bytes(10)
        .project_record_count(11)
        .derived_cache_size_bytes(12)
        .derived_cache_count(u64::MAX)
        .recursion_depth(14)
        .decompressed_output_bytes(15)
        .decompression_window_bytes(16)
        .name_nodes(17)
        .rendered_name_bytes(18)
        .expression_steps(19)
        .companion_depth(20)
        .page_entries(21)
        .query_pattern_size_bytes(22)
        .query_pattern_cache_bytes(23)
        .query_reports(24)
        .query_report_memory_bytes(25)
        .function_search_steps(26)
        .function_search_rounds(27)
        .build();
    let declarations: BoundDeclarations = ResourceBound::iter()
        .map(|bound| (bound, BoundRole::Identity))
        .collect();
    let owner = ResourceRunOwner::builder()
        .bounds(&configured)
        .declarations(&declarations)
        .build();
    owner.resources().identity_bounds()
}

fn expected_identity_limits() -> Value {
    json!([
        {"name":"api-request-size","unit":"bytes"},
        {"name":"api-response-size","unit":"bytes","limit":"1"},
        {"name":"api-decode-memory","unit":"bytes","limit":"2"},
        {"name":"input-size","unit":"bytes","limit":"3"},
        {"name":"declared-structure-size","unit":"bytes","limit":"4"},
        {"name":"entry-count","unit":"entries","limit":"5"},
        {"name":"pass-memory","unit":"bytes","limit":"6"},
        {"name":"queue-length","unit":"entries","limit":"7"},
        {"name":"pass-time-budget","unit":"milliseconds","limit":"8"},
        {"name":"project-file-size","unit":"bytes","limit":"9"},
        {"name":"project-record-size","unit":"bytes","limit":"10"},
        {"name":"project-record-count","unit":"entries","limit":"11"},
        {"name":"derived-cache-size","unit":"bytes","limit":"12"},
        {"name":"derived-cache-count","unit":"entries","limit":"18446744073709551615"},
        {"name":"recursion-depth","unit":"depth","limit":"14"},
        {"name":"decompressed-output","unit":"bytes","limit":"15"},
        {"name":"decompression-window","unit":"bytes","limit":"16"},
        {"name":"name-nodes","unit":"entries","limit":"17"},
        {"name":"rendered-name","unit":"bytes","limit":"18"},
        {"name":"expression-steps","unit":"steps","limit":"19"},
        {"name":"companion-depth","unit":"depth","limit":"20"},
        {"name":"page-entries","unit":"entries","limit":"21"},
        {"name":"query-pattern-size","unit":"bytes","limit":"22"},
        {"name":"query-pattern-cache","unit":"bytes","limit":"23"},
        {"name":"query-reports","unit":"entries","limit":"24"},
        {"name":"query-report-memory","unit":"bytes","limit":"25"},
        {"name":"function-search","unit":"steps","limit":"26"},
        {"name":"function-search-rounds","unit":"steps","limit":"27"}
    ])
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn complete_recipe_preserves_distinct_identities_providers_and_every_identity_limit() {
    let producer = Producer::builder()
        .name(ProducerName::new("native-λ-producer").unwrap())
        .version(ProducerVersion::new("native+exact-version").unwrap())
        .build();
    let input = InputIdentity::of_content(b"original-input");
    let request = AnalysisRequest::builder()
        .input(input)
        .producer(producer.clone())
        .additional_entries(vec![
            VirtualAddress::new(u64::MAX),
            VirtualAddress::new(0),
            VirtualAddress::new(u64::MAX),
        ])
        .minimum_string_characters(u32::MAX)
        .build();
    let identity = CacheIdentity::builder()
        .input(input)
        .producer(producer)
        .configuration(CacheConfiguration::of(b"cache-configuration"))
        .build();
    let bounds = distinct_identity_limits();
    let type_id = TypeId::from_digest([7; 32]);
    for scope in [
        Vec::new(),
        vec![
            OutputScope::Types {
                types: [type_id].into_iter().collect(),
                kinds: [FactKind::DataType].into_iter().collect(),
            },
            OutputScope::Address {
                input,
                stage: ImageStage::RuntimeImage,
                kinds: [FactKind::FunctionBoundaries].into_iter().collect(),
            },
        ],
    ] {
        for metadata in [None, Some(provider("metadata-λ"))] {
            for (stage, expected_stage) in [
                (ImageStage::FileImage, "IMAGE_STAGE_FILE_IMAGE"),
                (ImageStage::RuntimeImage, "IMAGE_STAGE_RUNTIME_IMAGE"),
            ] {
                let recipe = DerivedRecipe::builder()
                    .identity(identity.clone())
                    .request(request.clone())
                    .stage(stage)
                    .mapping(InputIdentity::of_content(b"mapping"))
                    .load_origin(provider("loader-λ"))
                    .decoder(provider("decoder-λ"))
                    .maybe_metadata(metadata.clone())
                    .artifact(ArtifactIdentity::new("native+complete-artifact").unwrap())
                    .bounds(bounds.clone())
                    .qualification(InputIdentity::of_content(b"qualification"))
                    .scope(scope.clone())
                    .build();
                let expected_producer =
                    json!({"name":"native-λ-producer","version":"native+exact-version"});
                let mut expected = json!({
                    "identity":{"input":input.to_string(),"producer":expected_producer,"configuration":identity.configuration().identity().to_string()},
                    "request":{"input":input.to_string(),"producer":expected_producer,"entryPoints":["18446744073709551615","0","18446744073709551615"],"minimumStringCharacters":4_294_967_295_u32},
                    "stage":expected_stage,
                    "mapping":recipe.mapping.to_string(),
                    "loadOrigin":expected_provider("loader-λ"),
                    "decoder":expected_provider("decoder-λ"),
                    "artifact":"native+complete-artifact",
                    "bounds":expected_identity_limits(),
                    "qualification":recipe.qualification.to_string()
                });
                if metadata.is_some() {
                    expected["metadata"] = expected_provider("metadata-λ");
                }
                if !scope.is_empty() {
                    expected["scope"] = json!([
                        {"types":{"typeIds":[type_id.to_string()],"kinds":["FACT_KIND_DATA_TYPE"]}},
                        {"address":{"input":input.to_string(),"stage":"IMAGE_STAGE_RUNTIME_IMAGE","kinds":["FACT_KIND_FUNCTION_BOUNDARIES"]}}
                    ]);
                }
                let projected = NativeRecipeMapping::recipe(&recipe);
                projected.validate().unwrap();
                survives(&projected);
                let context = precision_fixtures::checked_pass_context(
                    &ResourceBounds::default(),
                    precision_pass_host::PassBudget::resource_declarations(),
                );
                let mut budget = precision_pass_host::PassBudget::new(&context);
                let source_bounds = ResourceBounds::default();
                let source_memory = precision_resource_bounds::ScopedMemory::new(&source_bounds);
                let document =
                    precision_project_format::SourceDocument::parse(b"null", &source_memory)
                        .unwrap();
                let mut source_projection = None;
                let outcome = document
                    .project(&mut |source_context, _| {
                        precision_wire_model::project(&recipe, &mut |node| {
                            source_projection = Some(
                                super::super::source_projection::SourceProjection::recipe_in(
                                    source_context,
                                    node,
                                    &mut budget,
                                ),
                            );
                            std::ops::ControlFlow::Continue(())
                        })
                        .unwrap();
                        std::ops::ControlFlow::Continue(())
                    })
                    .unwrap();
                assert_eq!(outcome, precision_wire_model::Projection::Completed);
                let std::ops::ControlFlow::Continue(source_projection) =
                    source_projection.unwrap().unwrap()
                else {
                    panic!("recipe projection stopped")
                };
                assert_eq!(serde_json::to_value(source_projection).unwrap(), expected);
                let fixture = DistinctProduction {
                    recipe: &recipe,
                    read_revision: None,
                    mapping: Some(InputIdentity::of_content(b"mapping")),
                    bytes: 70,
                    memory: 71,
                    counts: DistinctCounts {
                        claims: 1,
                        reads: 2,
                        references: 3,
                        return_reads: 4,
                        return_queries: 5,
                        refusals: 6,
                    },
                    content_digest: InputIdentity::of_content(b"distinct production"),
                };
                let mut production = None;
                let outcome = document
                    .project(&mut |source_context, _| {
                        production = Some(
                            super::super::source_projection::SourceProjection::production(
                                source_context,
                                &fixture,
                                &source_bounds,
                                &mut budget,
                            ),
                        );
                        std::ops::ControlFlow::Continue(())
                    })
                    .unwrap();
                assert_eq!(outcome, precision_wire_model::Projection::Completed);
                let production = production.unwrap().unwrap();
                let std::ops::ControlFlow::Continue(production) = production else {
                    panic!("production projection stopped")
                };
                assert_eq!(
                    [
                        production.claim_rows,
                        production.read_rows,
                        production.reference_rows,
                        production.return_read_rows,
                        production.return_query_rows,
                        production.refusal_rows
                    ],
                    [1, 2, 3, 4, 5, 6]
                );
                assert_eq!(serde_json::to_value(&production.recipe).unwrap(), expected);
                assert_eq!(production.bytes, 70);
                assert!(production.bytes_verified);
                assert_eq!(
                    production.qualification_mapping,
                    fixture.mapping.map(|value| value.to_string())
                );
                assert_eq!(
                    production.content_digest,
                    fixture.content_digest.to_string()
                );
                let namespace = recipe.namespace().unwrap();
                let state = precision_journal::NamespaceState::Current;
                let summary = precision_journal::NamespaceSummary {
                    namespace,
                    recipe: recipe.clone(),
                    state: state.clone(),
                    read_revision: None,
                    claim_rows: 1,
                    read_rows: 2,
                    reference_rows: 3,
                    return_read_rows: 4,
                    return_query_rows: 5,
                    refusal_rows: 6,
                    content_digest: fixture.content_digest,
                    confirmed_content_digest: Some(fixture.content_digest),
                    producing_resources: None,
                    bytes: 70,
                    memory: 71,
                    bytes_verified: true,
                    qualification_mapping: fixture.mapping,
                    retention: None,
                };
                let mut projected_state = None;
                let outcome = document
                    .project(&mut |source_context, _| {
                        precision_wire_model::project(&state, &mut |node| {
                            projected_state =
                                Some(super::super::source_projection::SourceProjection::state(
                                    source_context,
                                    node,
                                    &mut budget,
                                    &mut |_| panic!("current state has no hold"),
                                ));
                            std::ops::ControlFlow::Continue(())
                        })
                        .unwrap();
                        std::ops::ControlFlow::Continue(())
                    })
                    .unwrap();
                assert_eq!(outcome, precision_wire_model::Projection::Completed);
                let std::ops::ControlFlow::Continue(projected_state) =
                    projected_state.unwrap().unwrap()
                else {
                    panic!("state projection stopped")
                };
                let source_summary = precision_contract::precision::analysis::v1::NativeNamespaceSummary {
                    namespace_id: namespace.identity().to_string(),
                    state: projected_state.into(),
                    confirmed_content_digest: Some(fixture.content_digest.to_string()),
                    availability: Some(precision_contract::precision::analysis::v1::native_namespace_summary::Availability::Available(Box::new(production))),
                    ..Default::default()
                };
                let owned_summary =
                    super::super::listing_mapping::NativeListingMapping::namespace_summary(
                        &summary,
                    );
                assert_eq!(
                    serde_json::to_value(source_summary).unwrap(),
                    serde_json::to_value(owned_summary).unwrap()
                );
                assert_eq!(serde_json::to_value(projected).unwrap(), expected);
            }
        }
    }
}

#[test]
fn empty_provider_inputs_and_request_entries_remain_empty() {
    let mut provider = provider("no-external-inputs");
    provider.frozen_inputs.clear();
    let projected = NativeRecipeMapping::provider(&provider);
    projected.validate().unwrap();
    survives(&projected);
    assert_eq!(projected.frozen_inputs, Vec::<String>::new());
    assert!(
        !serde_json::to_value(projected)
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("frozenInputs")
    );
    let request = AnalysisRequest::builder()
        .input(InputIdentity::of_content(b"empty-entry-image"))
        .producer(
            Producer::builder()
                .name(ProducerName::new("empty-entry-producer").unwrap())
                .version(ProducerVersion::new("1").unwrap())
                .build(),
        )
        .additional_entries(Vec::new())
        .minimum_string_characters(1)
        .build();
    let projected = NativeRecipeMapping::request(&request);
    projected.validate().unwrap();
    survives(&projected);
    assert_eq!(
        serde_json::to_value(projected).unwrap(),
        json!({"input":request.input.to_string(),"producer":{"name":"empty-entry-producer","version":"1"},"minimumStringCharacters":1})
    );
}
