use super::support::{artifact, counting_parts, descriptor, open, parts, rows};
use crate::support::{Workspace, human};
use precision_fixtures::CountingIcedDecoder;
use precision_operations::{AnalysisParts, ProviderRole, StaticCacheOutcome};
use precision_reproducibility::{ArtifactIdentity, ProviderReproducibility, UncachedReason};
use precision_resource_bounds::{IntoEnumIterator as _, ResourceBound, ResourceBounds};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[test]
fn all_typed_unidentified_providers_complete_uncached_without_publication() {
    for cause in [
        UncachedReason::UnknownProvider,
        UncachedReason::MutableConfiguration,
        UncachedReason::MissingArtifact,
        UncachedReason::UnidentifiedExternalInput,
    ] {
        let workspace = Workspace::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let provider = CountingIcedDecoder::builder()
            .calls(Arc::clone(&calls))
            .reproducibility(ProviderReproducibility::Uncached(cause))
            .build();
        let operations = open(
            &workspace,
            parts(Arc::new(provider)),
            ResourceBounds::default(),
        );
        let (path, input) = workspace.write_image("unattested.exe");
        operations
            .load_input(&path, &human("cache-test", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading must complete");
        let report = operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        assert!(
            matches!(report.cache(), StaticCacheOutcome::Uncached { provider: ProviderRole::PrimaryDecoder, cause: found } if *found == cause)
        );
        assert_ne!(report.report().functions, Vec::new());
        assert!(calls.load(Ordering::SeqCst) > 0);
        drop(operations);
        assert_eq!(rows(&workspace), Vec::new());
    }
}

#[test]
fn exact_request_and_same_version_decoder_artifacts_separate_real_namespaces() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let (path, input) = workspace.write_image("request.exe");
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    for (entries, threshold) in [
        (vec![], 4),
        (vec![], 5),
        (
            vec![precision_binary_model::VirtualAddress::new(
                crate::support::code_address(),
            )],
            4,
        ),
    ] {
        let result = operations
            .analyze_static_cached(input, &entries, threshold)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        assert!(matches!(
            result.cache(),
            StaticCacheOutcome::Published { .. }
        ));
    }
    drop(operations);
    assert_eq!(rows(&workspace).len(), 3);
    let changed = CountingIcedDecoder::builder()
        .calls(Arc::clone(&calls))
        .reproducibility(ProviderReproducibility::Attested(descriptor(
            "trusted-complete-test-decoder-b",
        )))
        .build();
    let operations = open(
        &workspace,
        parts(Arc::new(changed)),
        ResourceBounds::default(),
    );
    let result = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(matches!(
        result.cache(),
        StaticCacheOutcome::Published { .. }
    ));
    drop(operations);
    assert_eq!(rows(&workspace).len(), 4);
}

#[test]
fn response_size_alone_preserves_the_native_namespace_and_published_report_on_reopen() {
    use precision_journal::PublicationOutcome;

    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let (path, input) = workspace.write_image("client-limit.exe");
    operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .unwrap();
    let baseline = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .unwrap();
    let witness = super::support::published_witness(baseline.analysis.cache());
    assert!(matches!(
        baseline.publication,
        PublicationOutcome::Stored { .. }
    ));
    drop(operations);
    let initial_rows = rows(&workspace);
    assert_eq!(initial_rows.len(), 1);
    for offer in [0, 1, u64::MAX] {
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::ApiResponseSize, offer);
        let reopened = open(&workspace, counting_parts(&calls), bounds);
        assert_eq!(
            reopened.bounds().limit(ResourceBound::ApiResponseSize),
            offer
        );
        let repeat = reopened
            .produce_native(input, &[], 4)
            .unwrap()
            .continue_value()
            .unwrap();
        assert_eq!(repeat.namespace, baseline.namespace);
        assert!(matches!(
            repeat.publication,
            PublicationOutcome::Unchanged { .. }
        ));
        assert!(matches!(repeat.analysis.cache(),
            StaticCacheOutcome::Hit { witness: actual } if *actual == witness));
        drop(reopened);
        assert_eq!(rows(&workspace), initial_rows);
    }
}

#[test]
fn actual_per_item_declarations_separate_keys_and_other_limits_preserve_cache_hits() {
    for with_metadata in [false, true] {
        let workspace = Workspace::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let (path, input) = workspace.write_image("bounds.exe");
        let providers = || {
            let metadata = with_metadata.then(|| {
                Arc::new(precision_msvc_pelite::PeliteMsvcMetadata::attested(artifact()).unwrap())
                    as Arc<dyn precision_msvc::MsvcMetadata>
            });
            AnalysisParts::builder()
                .loader(Arc::new(
                    precision_loader_object::ObjectLoader::attested(artifact()).unwrap(),
                ))
                .primary_decoder(Arc::new(
                    CountingIcedDecoder::builder()
                        .calls(Arc::clone(&calls))
                        .reproducibility(ProviderReproducibility::Attested(descriptor(
                            "trusted-complete-test-decoder-a",
                        )))
                        .build(),
                ))
                .secondary_decoder(Arc::new(precision_decoder_yaxpeax_x86::YaxpeaxDecoder))
                .maybe_msvc_metadata(metadata)
                .native_analysis_artifact(artifact())
                .build()
        };
        let operations = open(&workspace, providers(), ResourceBounds::default());
        operations
            .load_input(&path, &human("cache-test", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading must complete");
        let baseline = operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        assert!(matches!(
            baseline.cache(),
            StaticCacheOutcome::Published { .. }
        ));
        drop(operations);
        for bound in ResourceBound::iter() {
            let mut bounds = ResourceBounds::default();
            bounds.set_limit(bound, bounds.limit(bound) + 1);
            let decoded_before = calls.load(Ordering::SeqCst);
            let operations = open(&workspace, providers(), bounds);
            let result = operations
                .analyze_static_cached(input, &[], 4)
                .unwrap()
                .continue_value()
                .expect("cached analysis must complete");
            let search_limit = matches!(
                bound,
                ResourceBound::FunctionSearch | ResourceBound::FunctionSearchRounds
            );
            if search_limit || (with_metadata && bound == ResourceBound::DeclaredStructureSize) {
                assert!(matches!(
                    result.cache(),
                    StaticCacheOutcome::Published { .. }
                ));
                assert!(calls.load(Ordering::SeqCst) > decoded_before);
            } else {
                assert!(
                    matches!(result.cache(), StaticCacheOutcome::Hit { .. }),
                    "{bound:?}"
                );
                assert_eq!(calls.load(Ordering::SeqCst), decoded_before, "{bound:?}");
            }
            assert_eq!(
                precision_project_format::encode_identity(result.report()).unwrap(),
                precision_project_format::encode_identity(baseline.report()).unwrap()
            );
            drop(operations);
        }
        // Baseline, each search limit, and the metadata limit only when that provider participates.
        assert_eq!(rows(&workspace).len(), if with_metadata { 4 } else { 3 });
    }
}

#[test]
fn returning_to_a_partial_search_reuses_only_that_report() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    // The second leaf has no incoming call and is found only by searching after the filler.
    let mut code = [0xcc; 21];
    code[0] = 0xc3;
    code[16..].copy_from_slice(&[0x8b, 0x44, 0x24, 4, 0xc3]);
    let (path, input) = workspace.write_image_with_code("limited.exe", &code);
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .unwrap();
    drop(operations);

    let mut first = None;
    for (partial, hit) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut bounds = ResourceBounds::default();
        if partial {
            bounds.set_limit(ResourceBound::FunctionSearchRounds, 0);
        }
        let operations = open(&workspace, counting_parts(&calls), bounds);
        let before = calls.load(Ordering::SeqCst);
        let result = operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .unwrap();
        if hit {
            assert!(matches!(result.cache(), StaticCacheOutcome::Hit { .. }));
            assert_eq!(calls.load(Ordering::SeqCst), before);
        } else {
            assert!(matches!(
                result.cache(),
                StaticCacheOutcome::Published { .. }
            ));
            assert!(calls.load(Ordering::SeqCst) > before);
        }
        let report = result.report();
        assert_eq!(report.functions.len(), if partial { 1 } else { 2 });
        assert_eq!(
            report.diagnostics.iter().any(|diagnostic| matches!(
                diagnostic.kind,
                precision_static_analysis::AnalysisDiagnosticKind::RoutineSearchStopped
            )),
            partial
        );
        if partial {
            let bytes = precision_project_format::encode_record(report).unwrap();
            if let Some(stored) = first.replace(bytes.clone()) {
                assert_eq!(bytes, stored);
            }
        }
    }
    assert_eq!(rows(&workspace).len(), 2);
}

#[test]
fn the_unused_secondary_decoder_preserves_an_actual_hit() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let (path, input) = workspace.write_image("secondary.exe");
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    drop(operations);
    let decoded = calls.load(Ordering::SeqCst);
    let primary = CountingIcedDecoder::builder()
        .calls(Arc::clone(&calls))
        .reproducibility(ProviderReproducibility::Attested(descriptor(
            "trusted-complete-test-decoder-a",
        )))
        .build();
    let parts = AnalysisParts::builder()
        .loader(Arc::new(
            precision_loader_object::ObjectLoader::attested(artifact()).unwrap(),
        ))
        .primary_decoder(Arc::new(primary))
        .secondary_decoder(Arc::new(precision_decoder_iced_x86::IcedDecoder))
        .native_analysis_artifact(artifact())
        .build();
    let operations = open(&workspace, parts, ResourceBounds::default());
    let report = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(matches!(report.cache(), StaticCacheOutcome::Hit { .. }));
    assert_eq!(calls.load(Ordering::SeqCst), decoded);
}

#[test]
fn metadata_presence_and_native_artifact_changes_separate_namespaces() {
    let workspace = Workspace::new();
    let (path, input) = workspace.write_image("metadata.exe");
    let metadata =
        Arc::new(precision_msvc_pelite::PeliteMsvcMetadata::attested(artifact()).unwrap())
            as Arc<dyn precision_msvc::MsvcMetadata>;
    for (native_artifact, metadata) in [
        (artifact(), None),
        (artifact(), Some(Arc::clone(&metadata))),
        (
            ArtifactIdentity::new("trusted-complete-test-composition-b").unwrap(),
            Some(metadata),
        ),
    ] {
        let parts = AnalysisParts::builder()
            .loader(Arc::new(
                precision_loader_object::ObjectLoader::attested(artifact()).unwrap(),
            ))
            .primary_decoder(Arc::new(
                precision_decoder_iced_x86::IcedDecoder::attested(artifact()).unwrap(),
            ))
            .secondary_decoder(Arc::new(precision_decoder_yaxpeax_x86::YaxpeaxDecoder))
            .maybe_msvc_metadata(metadata)
            .native_analysis_artifact(native_artifact)
            .build();
        let operations = open(&workspace, parts, ResourceBounds::default());
        operations
            .load_input(&path, &human("cache-test", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading must complete");
        let result = operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        assert!(matches!(
            result.cache(),
            StaticCacheOutcome::Published { .. }
        ));
        drop(operations);
    }
    assert_eq!(rows(&workspace).len(), 3);
}

#[derive(Debug)]
struct OriginProbe {
    calls: Arc<AtomicUsize>,
}

impl precision_loader::Loader for OriginProbe {
    fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
        precision_loader::Loader::resource_declarations(&precision_loader_object::ObjectLoader)
    }

    fn reproducibility(&self) -> ProviderReproducibility {
        assert_eq!(
            self.calls.fetch_add(1, Ordering::SeqCst),
            0,
            "a retained image never re-queries loader origin"
        );
        ProviderReproducibility::Attested(descriptor("trusted-complete-load-origin"))
    }
    fn load_in_context(
        &self,
        bytes: &[u8],
        context: &precision_pass_host::PassContext,
    ) -> Result<precision_loader::LoadedImage, precision_loader::LoadError> {
        precision_loader_object::ObjectLoader.load_in_context(bytes, context)
    }
}

#[test]
fn cached_image_reuse_retains_actual_loader_origin_without_requerying_it() {
    let workspace = Workspace::new();
    let origins = Arc::new(AtomicUsize::new(0));
    let providers = AnalysisParts::builder()
        .loader(Arc::new(OriginProbe {
            calls: Arc::clone(&origins),
        }))
        .primary_decoder(Arc::new(
            precision_decoder_iced_x86::IcedDecoder::attested(artifact()).unwrap(),
        ))
        .secondary_decoder(Arc::new(precision_decoder_yaxpeax_x86::YaxpeaxDecoder))
        .native_analysis_artifact(artifact())
        .build();
    let operations = open(&workspace, providers, ResourceBounds::default());
    let (path, input) = workspace.write_image("retained-origin.exe");
    let loaded = operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    assert!(matches!(
        loaded.load_origin(),
        ProviderReproducibility::Attested(_)
    ));
    let fresh = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(matches!(
        fresh.cache(),
        StaticCacheOutcome::Published { .. }
    ));
    let hit = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(matches!(hit.cache(), StaticCacheOutcome::Hit { .. }));
    assert_eq!(origins.load(Ordering::SeqCst), 1);
}

#[test]
fn native_artifact_absence_remains_a_distinct_observable_uncached_reason() {
    let workspace = Workspace::new();
    let providers = AnalysisParts::builder()
        .loader(Arc::new(
            precision_loader_object::ObjectLoader::attested(artifact()).unwrap(),
        ))
        .primary_decoder(Arc::new(
            precision_decoder_iced_x86::IcedDecoder::attested(artifact()).unwrap(),
        ))
        .secondary_decoder(Arc::new(precision_decoder_yaxpeax_x86::YaxpeaxDecoder))
        .build();
    let operations = open(&workspace, providers, ResourceBounds::default());
    let (path, input) = workspace.write_image("native-unknown.exe");
    operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let report = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(matches!(
        report.cache(),
        StaticCacheOutcome::Uncached {
            provider: ProviderRole::NativeAnalysis,
            cause: UncachedReason::MissingArtifact
        }
    ));
}

#[derive(Debug)]
struct DifferentInputLoader;

impl precision_loader::Loader for DifferentInputLoader {
    fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
        precision_loader::Loader::resource_declarations(&precision_loader_object::ObjectLoader)
    }

    fn load_in_context(
        &self,
        _: &[u8],
        context: &precision_pass_host::PassContext,
    ) -> Result<precision_loader::LoadedImage, precision_loader::LoadError> {
        precision_loader_object::ObjectLoader
            .load_in_context(&precision_fixtures::switch_image(), context)
    }
}

#[test]
fn a_loader_image_cannot_identify_different_actual_input_bytes() {
    let workspace = Workspace::new();
    let (path, input) = workspace.write_image("identity-mismatch.exe");
    let providers = AnalysisParts::builder()
        .loader(Arc::new(DifferentInputLoader))
        .primary_decoder(Arc::new(precision_decoder_iced_x86::IcedDecoder))
        .secondary_decoder(Arc::new(precision_decoder_yaxpeax_x86::YaxpeaxDecoder))
        .build();
    let operations = open(&workspace, providers, ResourceBounds::default());
    let error = operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap_err();
    assert!(
        matches!(error, precision_operations::OperationError::LoadedImageIdentity { expected, found } if expected == input && found == precision_binary_model::InputIdentity::of_content(&precision_fixtures::switch_image()))
    );
    drop(operations);
    assert_eq!(rows(&workspace), Vec::new());
}

#[derive(Debug)]
struct ReturnOnlyDecoder;

impl precision_decoder::Decoder for ReturnOnlyDecoder {
    fn name(&self) -> &'static str {
        "iced-x86"
    }
    fn reproducibility(&self) -> ProviderReproducibility {
        ProviderReproducibility::Attested(descriptor("trusted-complete-test-decoder-return-only"))
    }
    fn decode_typed(
        &self,
        bytes: &[u8],
        address: precision_binary_model::VirtualAddress,
    ) -> Result<precision_decoder::TypedInstruction, precision_decoder::DecodeError> {
        let decoded = precision_decoder_iced_x86::IcedDecoder.decode_typed(bytes, address)?;
        Ok(precision_decoder::TypedInstruction::builder()
            .length(decoded.length())
            .control_flow(precision_decoder::ControlFlow::Return)
            .build())
    }
    fn decode(
        &self,
        bytes: &[u8],
        address: precision_binary_model::VirtualAddress,
    ) -> Result<precision_decoder::DecodedInstruction, precision_decoder::DecodeError> {
        let decoded = precision_decoder_iced_x86::IcedDecoder.decode(bytes, address)?;
        Ok(precision_decoder::DecodedInstruction::builder()
            .typed(self.decode_typed(bytes, address)?)
            .mnemonic(decoded.mnemonic().clone())
            .operands(decoded.operands().to_vec())
            .address_operands(decoded.address_operands().to_vec())
            .build())
    }
}

#[test]
fn changed_primary_semantics_under_the_same_displayed_name_cannot_hit_a_previous_report() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let (path, input) = workspace.write_image("changed-semantics.exe");
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let original = precision_project_format::encode_record(
        operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete")
            .report(),
    )
    .unwrap();
    assert_eq!(operations.primary_decoder_name(), "iced-x86");
    drop(operations);
    let operations = open(
        &workspace,
        parts(Arc::new(ReturnOnlyDecoder)),
        ResourceBounds::default(),
    );
    assert_eq!(operations.primary_decoder_name(), "iced-x86");
    let changed = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(matches!(
        changed.cache(),
        StaticCacheOutcome::Published { .. }
    ));
    assert_ne!(
        precision_project_format::encode_record(changed.report()).unwrap(),
        original
    );
    let hit = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(matches!(hit.cache(), StaticCacheOutcome::Hit { .. }));
    assert_eq!(
        precision_project_format::encode_record(hit.report()).unwrap(),
        precision_project_format::encode_record(changed.report()).unwrap()
    );
    drop(operations);
    assert_eq!(rows(&workspace).len(), 2);
}
