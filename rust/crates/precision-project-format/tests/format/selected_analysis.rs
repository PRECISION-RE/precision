//! Exact selected recipes survive canonical persistence and format migration.

use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_claims::{
    Producer, ProducerVersion, SelectedAnalysis, SelectedAnalysisError, SelectedAnalysisSet,
};
use precision_project_format::{
    FormatVersion, ManifestError, ProjectManifest, RecordError, encode_record,
};
use precision_resource_bounds::ResourceBounds;

use crate::common::selected_analysis as selection;

#[test]
fn selection_order_and_exact_duplicates_have_one_persisted_identity() {
    let first = selection(b"first complete recipe", "first user");
    let second = selection(b"second complete recipe", "second user");
    let ordered = SelectedAnalysisSet::new(vec![first.clone(), second.clone()]).unwrap();
    let permuted =
        SelectedAnalysisSet::new(vec![second.clone(), first.clone(), second.clone()]).unwrap();
    assert_eq!(ordered, permuted);
    assert_eq!(ordered.selections().len(), 2);
    assert_eq!(
        serde_json::to_vec(&ordered).unwrap(),
        serde_json::to_vec(&permuted).unwrap()
    );
    assert_eq!(
        serde_json::from_slice::<SelectedAnalysisSet>(
            &serde_json::to_vec(&vec![second, first]).unwrap(),
        )
        .unwrap(),
        ordered
    );
    assert!(!ordered.is_empty());
    assert!(SelectedAnalysisSet::default().is_empty());
}

#[test]
fn conflicting_requests_and_attributions_never_choose_an_arrival_winner() {
    let first = selection(b"one complete recipe", "first user");
    let mut changed_input = first.clone();
    changed_input.request.input = InputIdentity::of_content(b"different original binary");
    let mut changed_roots = first.clone();
    changed_roots
        .request
        .additional_entries
        .push(VirtualAddress::new(0x0040_1000));
    let mut changed_parameter = first.clone();
    changed_parameter.request.minimum_string_characters += 1;
    let mut changed_provider = first.clone();
    changed_provider.request.producer = Producer::builder()
        .name(first.request.producer.name().clone())
        .version(ProducerVersion::new("2.0.0").unwrap())
        .build();
    let changed_author = selection(b"one complete recipe", "second user");
    for conflict in [
        changed_input,
        changed_roots,
        changed_parameter,
        changed_provider,
        changed_author,
    ] {
        for selections in [
            vec![first.clone(), conflict.clone()],
            vec![conflict.clone(), first.clone()],
        ] {
            assert_eq!(
                SelectedAnalysisSet::new(selections.clone()),
                Err(SelectedAnalysisError::ConflictingNamespace {
                    namespace: first.namespace
                })
            );
            assert!(
                serde_json::from_slice::<SelectedAnalysisSet>(
                    &serde_json::to_vec(&selections).unwrap()
                )
                .is_err()
            );
        }
    }
}

#[test]
fn selected_configuration_survives_a_forward_manifest_migration() {
    for format in [FormatVersion::new(0, 0, 1), FormatVersion::new(0, 0, 2)] {
        let selections =
            SelectedAnalysisSet::new(vec![selection(b"retained recipe", "actual user")]).unwrap();
        let original = ProjectManifest::builder()
            .format(format)
            .selected_analysis(selections.clone())
            .build();
        let bytes = original.to_bytes().unwrap();
        let target = FormatVersion::current();
        let parsed =
            ProjectManifest::parse_for_version(&bytes, &ResourceBounds::default(), &target)
                .unwrap();
        assert_eq!(parsed.to_bytes().unwrap(), bytes);
        assert_eq!(parsed.selected_analysis(), selections.selections());
        let migrated = parsed.into_format(target.clone()).unwrap();
        assert_eq!(migrated.selected_analysis(), selections.selections());
        assert_eq!(
            ProjectManifest::parse_for_version(
                &migrated.to_bytes().unwrap(),
                &ResourceBounds::default(),
                &target
            )
            .unwrap(),
            migrated
        );
        assert_eq!(
            ProjectManifest::builder()
                .build()
                .with_selected_analysis(selections)
                .selected_analysis(),
            original.selected_analysis()
        );
    }
}

#[test]
fn canonical_manifests_reject_noncanonical_selected_arrays() {
    let selections = SelectedAnalysisSet::new(vec![
        selection(b"one recipe", "user"),
        selection(b"another recipe", "user"),
    ])
    .unwrap();
    let manifest = ProjectManifest::builder()
        .selected_analysis(selections.clone())
        .build();
    let mut payload = serde_json::to_value(&manifest).unwrap();
    let mut reversed = selections.selections().to_vec();
    reversed.reverse();
    for invalid in [
        reversed,
        vec![
            selections.selections()[0].clone(),
            selections.selections()[0].clone(),
        ],
    ] {
        payload["selected_analysis"] = serde_json::to_value(invalid).unwrap();
        let mut bytes = encode_record(&payload).unwrap();
        bytes.push(b'\n');
        assert!(ProjectManifest::parse(&bytes, &ResourceBounds::default()).is_err());
    }
}

#[test]
fn persisted_selection_conflict_precedes_the_canonical_record_check() {
    let original = selection(b"one complete recipe", "first user");
    let conflict = selection(b"one complete recipe", "another user");
    let mut payload = serde_json::to_value(ProjectManifest::builder().build()).unwrap();
    let expected = SelectedAnalysisError::ConflictingNamespace {
        namespace: original.namespace,
    };
    payload["selected_analysis"] = serde_json::to_value([original, conflict]).unwrap();
    let mut bytes = encode_record(&payload).unwrap();
    bytes.push(b'\n');
    let refused = ProjectManifest::parse(&bytes, &ResourceBounds::default());
    let Err(ManifestError::Record(RecordError::Malformed(source))) = refused else {
        panic!("the manifest must preserve the owned selection refusal: {refused:?}");
    };
    assert!(source.is_data());
    assert!(
        source.to_string().starts_with(&expected.to_string()),
        "{source}"
    );
}

#[test]
fn an_empty_selected_view_preserves_the_historical_manifest_shape() {
    let manifest = ProjectManifest::builder().build();
    assert_eq!(manifest.selected_analysis(), []);
    let payload = serde_json::to_value(&manifest).unwrap();
    assert!(payload.get("selected_analysis").is_none());
    let bytes = manifest.to_bytes().unwrap();
    assert_eq!(
        ProjectManifest::parse(&bytes, &ResourceBounds::default())
            .unwrap()
            .to_bytes()
            .unwrap(),
        bytes
    );
}

fn manifest(selections: Vec<SelectedAnalysis>) -> ProjectManifest {
    ProjectManifest::builder()
        .format(FormatVersion::new(0, 0, 2))
        .selected_analysis(SelectedAnalysisSet::new(selections).unwrap())
        .build()
}

fn merged_selections(
    base: &ProjectManifest,
    ours: &ProjectManifest,
    theirs: &ProjectManifest,
) -> Vec<SelectedAnalysis> {
    precision_project_format::ManifestMerge::merge(
        Some(base),
        ours,
        theirs,
        &ResourceBounds::default(),
    )
    .unwrap()
    .merged()
    .selected_analysis()
    .to_vec()
}

#[test]
fn a_selection_added_on_one_side_survives_the_merge_in_either_order() {
    let kept = selection(b"added recipe", "actual user");
    let base = manifest(vec![]);
    let added = manifest(vec![kept.clone()]);
    let unchanged = manifest(vec![]);
    assert_eq!(
        merged_selections(&base, &added, &unchanged),
        vec![kept.clone()]
    );
    assert_eq!(merged_selections(&base, &unchanged, &added), vec![kept]);
}

#[test]
fn a_selection_removed_on_one_side_and_unchanged_on_the_other_is_removed() {
    let retained = selection(b"removed recipe", "actual user");
    let base = manifest(vec![retained.clone()]);
    let removed = manifest(vec![]);
    assert_eq!(merged_selections(&base, &removed, &base), Vec::new());
    assert_eq!(merged_selections(&base, &base, &removed), Vec::new());
}

#[test]
fn the_same_selection_on_both_sides_is_kept_once() {
    let shared = selection(b"shared recipe", "actual user");
    let base = manifest(vec![]);
    let both = manifest(vec![shared.clone()]);
    assert_eq!(merged_selections(&base, &both, &both), vec![shared]);
}

#[test]
fn two_users_selecting_one_recipe_merge_to_one_selection_in_either_order() {
    let first = selection(b"shared recipe", "first user");
    let second = selection(b"shared recipe", "second user");
    let base = manifest(vec![]);
    let by_first = manifest(vec![first.clone()]);
    let by_second = manifest(vec![second.clone()]);
    let forward = precision_project_format::ManifestMerge::merge(
        Some(&base),
        &by_first,
        &by_second,
        &ResourceBounds::default(),
    )
    .unwrap();
    let backward = precision_project_format::ManifestMerge::merge(
        Some(&base),
        &by_second,
        &by_first,
        &ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(forward.conflicts(), []);
    assert_eq!(backward.conflicts(), []);
    assert_eq!(forward.merged(), backward.merged());
    let kept = forward.merged().selected_analysis();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].namespace, first.namespace);
    assert_eq!(kept[0].request, first.request);
}

#[test]
fn two_different_requests_under_one_namespace_are_a_typed_conflict_in_either_order() {
    let first = selection(b"divergent recipe", "first user");
    let mut second = selection(b"divergent recipe", "second user");
    second.request = precision_claims::AnalysisRequest::builder()
        .input(InputIdentity::of_content(b"another binary"))
        .producer(first.request.producer.clone())
        .additional_entries(vec![])
        .minimum_string_characters(9)
        .build();
    let namespace = first.namespace;
    let base = manifest(vec![]);
    let first = manifest(vec![first]);
    let second = manifest(vec![second]);
    let forward = precision_project_format::ManifestMerge::merge(
        Some(&base),
        &first,
        &second,
        &ResourceBounds::default(),
    )
    .unwrap();
    let backward = precision_project_format::ManifestMerge::merge(
        Some(&base),
        &second,
        &first,
        &ResourceBounds::default(),
    )
    .unwrap();
    let expected = [precision_project_format::ManifestConflict::SelectedAnalysis { namespace }];
    assert_eq!(forward.conflicts(), expected);
    assert_eq!(backward.conflicts(), expected);
    assert_eq!(forward.merged().selected_analysis(), &[]);
    assert_eq!(forward.merged(), backward.merged());
}
