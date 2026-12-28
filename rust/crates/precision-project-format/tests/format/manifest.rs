//! The project manifest: one canonical record, read with the same strictness as the entity files.

use precision_binary_model::InputIdentity;
use precision_claims::{Combiner, FactKind, KindPolicy, Policy, RankEntry, SourceClass};
use precision_project_format::{
    FormatError, FormatVersion, ManifestError, ProjectManifest, RecordError,
};
use precision_resource_bounds::ResourceBounds;

fn bounds() -> ResourceBounds {
    ResourceBounds::default()
}

#[test]
fn qualified_forward_reading_preserves_semantics_and_exact_historical_bytes() {
    for format in [FormatVersion::new(0, 0, 1), FormatVersion::new(0, 0, 2)] {
        let original = ProjectManifest::builder()
            .format(format)
            .inputs(vec![input(b"original")])
            .policy(Policy::default())
            .build();
        let bytes = original.to_bytes().unwrap();
        let target = FormatVersion::current();
        let parsed = ProjectManifest::parse_for_version(&bytes, &bounds(), &target).unwrap();
        assert_eq!(parsed, original);
        assert_eq!(parsed.to_bytes().unwrap(), bytes);
        let advanced = parsed.into_format(target.clone()).unwrap();
        assert_eq!(advanced.inputs(), original.inputs());
        assert_eq!(advanced.policy(), original.policy());
        assert_eq!(advanced.format(), &target);
        assert_eq!(
            ProjectManifest::parse_for_version(&advanced.to_bytes().unwrap(), &bounds(), &target)
                .unwrap(),
            advanced
        );
        for format in [FormatVersion::new(0, 0, 0), FormatVersion::new(9, 0, 0)] {
            let file = ProjectManifest::builder().format(format.clone()).build();
            let error =
                ProjectManifest::parse_for_version(&file.to_bytes().unwrap(), &bounds(), &target)
                    .unwrap_err();
            if format < target {
                assert!(matches!(
                    error,
                    ManifestError::Format(FormatError::UpgradeUnavailable { .. })
                ));
            } else {
                assert!(matches!(
                    error,
                    ManifestError::Format(FormatError::Newer { .. })
                ));
            }
        }
    }
}

fn input(content: &[u8]) -> InputIdentity {
    InputIdentity::of_content(content)
}

fn manifest() -> ProjectManifest {
    ProjectManifest::builder()
        .inputs(vec![input(b"second"), input(b"first")])
        .build()
}

#[test]
fn the_inputs_are_sorted_and_freed_of_duplicates() {
    let built = ProjectManifest::builder()
        .inputs(vec![input(b"b"), input(b"a"), input(b"b")])
        .build();
    let mut expected = vec![input(b"a"), input(b"b")];
    expected.sort();
    assert_eq!(built.inputs(), expected);
}

#[test]
fn an_input_added_to_a_manifest_keeps_the_inputs_sorted_and_freed_of_duplicates() {
    let base = ProjectManifest::builder().inputs(vec![input(b"b")]).build();

    let extended = base.clone().with_input(input(b"a")).with_input(input(b"b"));

    let mut expected = vec![input(b"a"), input(b"b")];
    expected.sort();
    assert_eq!(extended.inputs(), expected);
    assert_eq!(extended.policy(), base.policy());
    assert_eq!(extended.format(), base.format());
}

#[test]
fn a_policy_set_on_a_manifest_replaces_the_policy_only() {
    let base = manifest();
    let heuristics_first = Policy::builder()
        .names(
            KindPolicy::builder()
                .combiner(Combiner::PrimaryWithAliases)
                .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic)])
                .build(),
        )
        .comments(Policy::default().base(FactKind::Comment).clone())
        .build()
        .unwrap();

    let replaced = base.clone().with_policy(heuristics_first.clone());

    assert_eq!(replaced.policy(), &heuristics_first);
    assert_ne!(replaced.policy(), base.policy());
    assert_eq!(replaced.inputs(), base.inputs());
    assert_eq!(replaced.format(), base.format());
}

#[test]
fn a_new_manifest_has_the_current_format_and_the_default_policy() {
    let built = ProjectManifest::builder().build();
    assert_eq!(built.format(), &FormatVersion::current());
    assert_eq!(built.policy(), &Policy::default());
    assert_eq!(built.inputs(), []);
}

#[test]
fn the_manifest_is_one_canonical_record_and_a_line_feed() {
    let bytes = manifest().to_bytes().unwrap();
    assert!(bytes.ends_with(b"\n"));
    assert_eq!(bytes.split(|byte| *byte == b'\n').count(), 2);
    assert!(bytes.starts_with(br#"{"format":"#));
}

#[test]
fn reading_a_written_manifest_gives_the_same_manifest_and_the_same_bytes() {
    let original = manifest();
    let bytes = original.to_bytes().unwrap();
    let read = ProjectManifest::parse(&bytes, &bounds()).unwrap();
    assert_eq!(read, original);
    assert_eq!(read.to_bytes().unwrap(), bytes);
}

#[test]
fn a_manifest_of_a_newer_format_is_refused_even_when_it_holds_members_unknown_here() {
    let newer = br#"{"format":"999.0.0","members_of_the_future":[1,2,3]}
"#;
    let error = ProjectManifest::parse(newer, &bounds()).unwrap_err();
    assert!(matches!(
        error,
        ManifestError::Format(FormatError::Newer { .. })
    ));
}

#[test]
fn a_manifest_without_a_readable_format_is_refused() {
    for bytes in [
        b"{}\n".as_slice(),
        b"{\"format\":3}\n".as_slice(),
        b"{\"format\":\"three\"}\n".as_slice(),
        b"not json\n".as_slice(),
    ] {
        assert!(
            matches!(
                ProjectManifest::parse(bytes, &bounds()),
                Err(ManifestError::UnreadableFormat(_))
            ),
            "{}",
            String::from_utf8_lossy(bytes)
        );
    }
}

#[test]
fn a_manifest_without_the_final_line_feed_is_refused() {
    let bytes = manifest().to_bytes().unwrap();
    assert!(matches!(
        ProjectManifest::parse(&bytes[..bytes.len() - 1], &bounds()),
        Err(ManifestError::MissingFinalNewline)
    ));
}

#[test]
fn a_hand_edited_manifest_in_another_spelling_is_refused() {
    let spaced = String::from_utf8(manifest().to_bytes().unwrap())
        .unwrap()
        .replacen(',', ", ", 1);
    assert!(matches!(
        ProjectManifest::parse(spaced.as_bytes(), &bounds()),
        Err(ManifestError::Record(RecordError::NotCanonical))
    ));
}

#[test]
fn a_manifest_with_an_unknown_member_of_the_current_format_is_refused() {
    let current = FormatVersion::current();
    let text = format!(
        "{{\"extra\":1,\"format\":\"{current}\",\"inputs\":[],\"policy\":{}}}\n",
        serde_json::to_string(&Policy::default()).unwrap()
    );
    assert!(ProjectManifest::parse(text.as_bytes(), &bounds()).is_err());
}

#[test]
fn inputs_that_are_not_sorted_are_refused() {
    let mut unsorted = vec![input(b"first"), input(b"second")];
    unsorted.sort();
    unsorted.reverse();
    let value = serde_json::json!({
        "format": FormatVersion::current(),
        "inputs": unsorted,
        "policy": Policy::default(),
    });
    let mut canonical = serde_json_canonicalizer::to_string(&value).unwrap();
    canonical.push('\n');
    assert!(matches!(
        ProjectManifest::parse(canonical.as_bytes(), &bounds()),
        Err(ManifestError::InputsNotCanonical)
    ));
}

#[test]
fn a_manifest_over_the_file_size_bound_is_refused() {
    let bytes = manifest().to_bytes().unwrap();
    let small = ResourceBounds::builder()
        .project_file_size_bytes(bytes.len() as u64 - 1)
        .build();
    assert!(matches!(
        ProjectManifest::parse(&bytes, &small),
        Err(ManifestError::Bound(_))
    ));
}

#[test]
fn a_manifest_with_only_name_and_comment_policy_remains_byte_identical() {
    let mut stored = serde_json::to_value(manifest()).unwrap();
    stored["policy"]
        .as_object_mut()
        .unwrap()
        .remove("no_return");
    let mut bytes = precision_project_format::encode_record(&stored).unwrap();
    bytes.push(b'\n');
    let parsed = ProjectManifest::parse(&bytes, &bounds()).unwrap();
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    assert_eq!(parsed.policy(), &Policy::default());
}

#[test]
fn an_explicit_return_policy_round_trips_and_rejects_an_incompatible_combiner() {
    let base = Policy::default();
    let custom = KindPolicy::builder()
        .combiner(Combiner::RefutableReturn)
        .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic)])
        .build();
    let policy = Policy::builder()
        .names(base.base(FactKind::Name).clone())
        .comments(base.base(FactKind::Comment).clone())
        .no_return(custom.clone())
        .build()
        .unwrap();
    let file = manifest().with_policy(policy);
    let parsed = ProjectManifest::parse(&file.to_bytes().unwrap(), &bounds()).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.policy().base(FactKind::NoReturn), &custom);
    assert!(
        Policy::builder()
            .names(base.base(FactKind::Name).clone())
            .comments(base.base(FactKind::Comment).clone())
            .no_return(base.base(FactKind::Name).clone())
            .build()
            .is_err()
    );
}

#[test]
fn an_explicit_boundary_policy_round_trips_and_rejects_a_wrong_combiner() {
    let base = Policy::default();
    let custom = KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic)])
        .build();
    let policy = Policy::builder()
        .names(base.base(FactKind::Name).clone())
        .comments(base.base(FactKind::Comment).clone())
        .function_boundaries(custom.clone())
        .build()
        .unwrap();
    let file = manifest().with_policy(policy);
    let bytes = file.to_bytes().unwrap();
    let parsed = ProjectManifest::parse(&bytes, &bounds()).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    assert_eq!(parsed.policy().base(FactKind::FunctionBoundaries), &custom);
    assert!(
        Policy::builder()
            .names(base.base(FactKind::Name).clone())
            .comments(base.base(FactKind::Comment).clone())
            .function_boundaries(base.base(FactKind::Name).clone())
            .build()
            .is_err()
    );
}

#[test]
fn an_explicit_target_policy_round_trips_and_rejects_an_incompatible_combiner() {
    let base = Policy::default();
    let custom = KindPolicy::builder()
        .combiner(Combiner::ProvenanceUnion)
        .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic)])
        .build();
    let policy = Policy::builder()
        .names(base.base(FactKind::Name).clone())
        .comments(base.base(FactKind::Comment).clone())
        .call_targets(custom.clone())
        .build()
        .unwrap();
    let file = manifest().with_policy(policy);
    let bytes = file.to_bytes().unwrap();
    let parsed = ProjectManifest::parse(&bytes, &bounds()).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    assert_eq!(parsed.policy().base(FactKind::CallTargets), &custom);
    assert!(
        Policy::builder()
            .names(base.base(FactKind::Name).clone())
            .comments(base.base(FactKind::Comment).clone())
            .call_targets(base.base(FactKind::Name).clone())
            .build()
            .is_err()
    );
}

#[test]
fn an_explicit_reference_policy_round_trips_and_rejects_an_incompatible_combiner() {
    let base = Policy::default();
    let custom = KindPolicy::builder()
        .combiner(Combiner::ProvenanceUnion)
        .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic)])
        .build();
    let policy = Policy::builder()
        .names(base.base(FactKind::Name).clone())
        .comments(base.base(FactKind::Comment).clone())
        .cross_references(custom.clone())
        .build()
        .unwrap();
    let file = manifest().with_policy(policy);
    let bytes = file.to_bytes().unwrap();
    let parsed = ProjectManifest::parse(&bytes, &bounds()).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    assert_eq!(parsed.policy().base(FactKind::CrossReferences), &custom);
    assert!(
        Policy::builder()
            .names(base.base(FactKind::Name).clone())
            .comments(base.base(FactKind::Comment).clone())
            .cross_references(base.base(FactKind::Name).clone())
            .build()
            .is_err()
    );
}

#[test]
fn custom_switch_policies_round_trip_and_validate_each_combiner() {
    let base = Policy::default();
    let layout = KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(vec![RankEntry::any(SourceClass::ForeignImport)])
        .build();
    let targets = KindPolicy::builder()
        .combiner(Combiner::ProvenanceUnion)
        .ranking(vec![RankEntry::any(SourceClass::DynamicObservation)])
        .build();
    let policy = Policy::builder()
        .names(base.base(FactKind::Name).clone())
        .comments(base.base(FactKind::Comment).clone())
        .switch_layout(layout.clone())
        .switch_targets(targets.clone())
        .build()
        .unwrap();
    let file = manifest().with_policy(policy);
    let bytes = file.to_bytes().unwrap();
    let parsed = ProjectManifest::parse(&bytes, &bounds()).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    assert_eq!(parsed.policy().base(FactKind::SwitchLayout), &layout);
    assert_eq!(parsed.policy().base(FactKind::SwitchTargets), &targets);
    assert!(
        Policy::builder()
            .names(base.base(FactKind::Name).clone())
            .comments(base.base(FactKind::Comment).clone())
            .switch_layout(targets)
            .build()
            .is_err()
    );
    assert!(
        Policy::builder()
            .names(base.base(FactKind::Name).clone())
            .comments(base.base(FactKind::Comment).clone())
            .switch_targets(layout)
            .build()
            .is_err()
    );
}

#[test]
fn custom_convention_policy_and_parameter_override_round_trip() {
    use precision_abi::ParameterIndex;
    use precision_claims::{FactComponent, FactKey, OverrideTarget, PolicyOverride};
    let base = Policy::default();
    let custom = KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(vec![RankEntry::any(SourceClass::ImportedSource)])
        .build();
    let target = FactKey::builder()
        .element(super::common::element(0x1000))
        .kind(FactKind::CallingConvention)
        .build()
        .with_component(FactComponent::Parameter {
            index: ParameterIndex::new(0),
        });
    let attribution =
        super::common::name_claim(0x1000, "name", SourceClass::HumanDecision, "author")
            .content()
            .attribution()
            .clone();
    let policy = Policy::builder()
        .names(base.base(FactKind::Name).clone())
        .comments(base.base(FactKind::Comment).clone())
        .calling_convention(custom.clone())
        .overrides(vec![
            PolicyOverride::builder()
                .target(OverrideTarget::Fact { fact: target })
                .policy(custom.clone())
                .decided_by(attribution)
                .build(),
        ])
        .build()
        .unwrap();
    let file = manifest().with_policy(policy);
    let bytes = file.to_bytes().unwrap();
    let parsed = ProjectManifest::parse(&bytes, &bounds()).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    assert_eq!(parsed.policy().base(FactKind::CallingConvention), &custom);
    assert_eq!(parsed.policy().for_fact(&target), &custom);
    assert!(
        Policy::builder()
            .names(base.base(FactKind::Name).clone())
            .comments(base.base(FactKind::Comment).clone())
            .calling_convention(base.base(FactKind::Name).clone())
            .build()
            .is_err()
    );
}

#[test]
fn type_and_prototype_policy_extensions_round_trip_without_changing_default_bytes() {
    let base = Policy::default();
    let custom = KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(vec![RankEntry::any(SourceClass::ImportedSource)])
        .build();
    let policy = Policy::builder()
        .names(base.base(FactKind::Name).clone())
        .comments(base.base(FactKind::Comment).clone())
        .data_type(custom.clone())
        .prototype(custom.clone())
        .build()
        .unwrap();
    let file = manifest().with_policy(policy);
    let bytes = file.to_bytes().unwrap();
    let parsed = ProjectManifest::parse(&bytes, &bounds()).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    for kind in [FactKind::DataType, FactKind::Prototype] {
        assert_eq!(parsed.policy().base(kind), &custom);
    }
    for policy in [
        Policy::builder()
            .names(base.base(FactKind::Name).clone())
            .comments(base.base(FactKind::Comment).clone())
            .data_type(base.base(FactKind::Name).clone())
            .build(),
        Policy::builder()
            .names(base.base(FactKind::Name).clone())
            .comments(base.base(FactKind::Comment).clone())
            .prototype(base.base(FactKind::Name).clone())
            .build(),
    ] {
        assert!(policy.is_err());
    }
    let default = serde_json::to_value(base).unwrap();
    assert!(default.get("data_type").is_none());
    assert!(default.get("prototype").is_none());
}

#[test]
fn ordered_source_controls_round_trip_with_exact_deciders_and_bounded_canonical_bytes() {
    use precision_claims::{SourceActivation, SourceActivationOverride, SourceSelector};
    let original = manifest();
    let original_bytes = original.to_bytes().unwrap();
    let selector = SourceSelector::builder()
        .source(SourceClass::DebugInformation)
        .build();
    let decider =
        super::common::name_claim(0x1000, "review", SourceClass::HumanDecision, "reviewer")
            .content()
            .attribution()
            .clone();
    let entry = |activation| {
        SourceActivationOverride::builder()
            .selector(selector.clone())
            .activation(activation)
            .decided_by(decider.clone())
            .build()
    };
    let disabled = entry(SourceActivation::Disabled);
    let enabled = entry(SourceActivation::Enabled);
    let policy = original
        .policy()
        .clone()
        .with_source_override(disabled.clone())
        .with_source_override(enabled.clone());
    let file = original.clone().with_policy(policy);
    let bytes = file.to_bytes().unwrap();
    let parsed = ProjectManifest::parse(&bytes, &bounds()).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.policy().source_overrides(), &[disabled, enabled]);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    assert_eq!(original.to_bytes().unwrap(), original_bytes);
    let small = ResourceBounds::builder()
        .project_file_size_bytes(bytes.len() as u64 - 1)
        .build();
    assert!(matches!(
        ProjectManifest::parse(&bytes, &small),
        Err(ManifestError::Bound(_))
    ));
    let mut invalid = serde_json::to_value(&file).unwrap();
    invalid["policy"]["source_overrides"][0]["selector"]["producer"] = serde_json::json!("");
    let mut invalid_bytes = precision_project_format::encode_record(&invalid).unwrap();
    invalid_bytes.push(b'\n');
    assert!(ProjectManifest::parse(&invalid_bytes, &bounds()).is_err());
}
