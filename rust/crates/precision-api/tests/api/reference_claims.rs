//! What claims, closed sets and the report together answer about one reference.

use precision_api::PolicyMapping;
use precision_claims::{FactKind, KindPolicy, OverrideTarget, Policy, RankEntry, SourceClass};
use precision_contract::precision::analysis::v1 as analysis_wire;
use precision_contract::precision::annotation::v1::{
    CrossReferenceKind, OverrideArbitrationPolicyRequest, ReferenceMembership, SetExtent,
};
use precision_contract::precision::location::v1::{ImageStage, StagedAddress};
use precision_contract::precision::query::v1::{ReferencesRequest, ReferencesResponse};
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, msvc_object_tables_image, switch_image};
use precision_transport::LocalTransport;

use crate::support::queries::{
    Analysed, Project, call_targets, cross_reference, file, json, mentions, queried, row, runtime,
    staged, switch_targets,
};
use crate::support::query_images::*;
use crate::support::{Harness, attested_metadata_native_parts, human, llm};

const STAGES: [ImageStage; 2] = [
    ImageStage::IMAGE_STAGE_FILE_IMAGE,
    ImageStage::IMAGE_STAGE_RUNTIME_IMAGE,
];
/// An address a closed set lists in place of the callee of the direct call.
const ELSEWHERE: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x30;
/// The dispatch of the switch image and a destination its table does not list.
const DISPATCH: u64 = SMALL_IMAGE_TEXT_ADDRESS + 5;
const FIRST_CASE: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x20;
const SECOND_CASE: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x30;
const UNLISTED_CASE: u64 = SMALL_IMAGE_TEXT_ADDRESS + 0x50;

fn request(input: &str, address: u64) -> ReferencesRequest {
    ReferencesRequest {
        input: input.to_owned(),
        address: queried(&runtime(address)).into(),
        ..Default::default()
    }
}

async fn to(analysed: &Analysed, address: u64) -> ReferencesResponse {
    analysed
        .queries()
        .references_to(request(&analysed.input, address))
        .await
        .unwrap()
        .into_owned()
}

async fn from(analysed: &Analysed, address: u64) -> ReferencesResponse {
    analysed
        .queries()
        .references_from(request(&analysed.input, address))
        .await
        .unwrap()
        .into_owned()
}

/// The support of one relation of a row, its stating claims and its excluding claims.
fn relation_of(found: &serde_json::Value, kind: &str) -> (String, Vec<String>, Vec<String>) {
    let relation = found["relations"]
        .as_array()
        .and_then(|relations| {
            relations
                .iter()
                .find(|relation| relation["relation"] == kind)
        })
        .unwrap_or_else(|| panic!("no {kind} in {found}"));
    let claims = |field: &str| -> Vec<String> {
        relation[field]
            .as_array()
            .into_iter()
            .flatten()
            .map(|claim| claim.as_str().unwrap().to_owned())
            .collect()
    };
    (
        relation["support"].as_str().unwrap().to_owned(),
        claims("claimIds"),
        claims("excludingClaimIds"),
    )
}

fn call_relation(found: &serde_json::Value) -> (String, Vec<String>, Vec<String>) {
    relation_of(found, "CROSS_REFERENCE_KIND_CALL")
}

fn data_relation(found: &serde_json::Value) -> (String, Vec<String>, Vec<String>) {
    relation_of(found, "CROSS_REFERENCE_KIND_DATA")
}

/// What `relation_of` reads of a relation with `support`, stated by `stating` and excluded by `excluding`.
fn cited(
    support: &str,
    stating: &[&str],
    excluding: &[&str],
) -> (String, Vec<String>, Vec<String>) {
    let owned = |claims: &[&str]| claims.iter().map(|&claim| claim.to_owned()).collect();
    (support.to_owned(), owned(stating), owned(excluding))
}

#[tokio::test]
async fn an_exclusion_is_cited_although_another_relation_is_asserted() {
    let analysed = Analysed::new(&reference_image()).await;
    let data = analysed
        .decide(
            runtime(SLOT_CALL),
            cross_reference(
                CrossReferenceKind::CROSS_REFERENCE_KIND_DATA,
                runtime(SLOT),
                ReferenceMembership::REFERENCE_MEMBERSHIP_INCLUDED,
            ),
        )
        .await;
    let excluded = analysed
        .decide(
            runtime(SLOT_CALL),
            cross_reference(
                CrossReferenceKind::CROSS_REFERENCE_KIND_CALL,
                runtime(SLOT),
                ReferenceMembership::REFERENCE_MEMBERSHIP_EXCLUDED,
            ),
        )
        .await;

    let found = row(&json(&to(&analysed, SLOT).await), SLOT_CALL, Some(SLOT));

    assert_eq!(
        call_relation(&found),
        cited("ROW_SUPPORT_EXCLUDED_BY_CLAIM", &[], &[&excluded])
    );
    assert_eq!(
        data_relation(&found),
        cited("ROW_SUPPORT_CLAIM", &[&data], &[])
    );
}

#[tokio::test]
async fn an_exclusion_of_the_operand_of_a_call_through_a_slot_is_cited() {
    let analysed = Analysed::new(&reference_image()).await;
    let excluded = analysed
        .decide(
            runtime(SLOT_CALL),
            cross_reference(
                CrossReferenceKind::CROSS_REFERENCE_KIND_DATA,
                runtime(SLOT),
                ReferenceMembership::REFERENCE_MEMBERSHIP_EXCLUDED,
            ),
        )
        .await;

    let found = row(&json(&to(&analysed, SLOT).await), SLOT_CALL, Some(SLOT));

    assert_eq!(
        data_relation(&found),
        cited("ROW_SUPPORT_EXCLUDED_BY_CLAIM", &[], &[&excluded])
    );
}

#[tokio::test]
async fn a_claim_of_another_relation_leaves_the_report_relation_stated() {
    let analysed = Analysed::new(&reference_image()).await;
    let call = analysed
        .decide(
            runtime(IMMEDIATE_PUSH),
            cross_reference(
                CrossReferenceKind::CROSS_REFERENCE_KIND_CALL,
                runtime(SLOT),
                ReferenceMembership::REFERENCE_MEMBERSHIP_INCLUDED,
            ),
        )
        .await;

    let found = row(
        &json(&to(&analysed, SLOT).await),
        IMMEDIATE_PUSH,
        Some(SLOT),
    );

    assert_eq!(
        call_relation(&found),
        cited("ROW_SUPPORT_CLAIM", &[&call], &[])
    );
    assert_eq!(
        data_relation(&found),
        cited("ROW_SUPPORT_REPORT_CANDIDATE", &[], &[])
    );
}

/// Every way to state a direct call crossed with every way to exclude it, at every pair of stages.
#[tokio::test]
async fn every_exclusion_of_a_call_is_cited_beside_every_statement_of_it() {
    let mut failures = Vec::new();
    for include_as_targets in [false, true] {
        for exclude_by_closure in [false, true] {
            for include_stage in STAGES {
                for exclude_stage in STAGES {
                    let analysed = Analysed::new(&reference_image()).await;
                    let include = if include_as_targets {
                        call_targets(
                            vec![staged(include_stage, CALLEE)],
                            SetExtent::SET_EXTENT_OPEN,
                        )
                    } else {
                        cross_reference(
                            CrossReferenceKind::CROSS_REFERENCE_KIND_CALL,
                            staged(include_stage, CALLEE),
                            ReferenceMembership::REFERENCE_MEMBERSHIP_INCLUDED,
                        )
                    };
                    let stating = analysed
                        .decide(staged(include_stage, DIRECT_CALL), include)
                        .await;
                    let exclude = if exclude_by_closure {
                        call_targets(
                            vec![staged(exclude_stage, ELSEWHERE)],
                            SetExtent::SET_EXTENT_CLOSED,
                        )
                    } else {
                        cross_reference(
                            CrossReferenceKind::CROSS_REFERENCE_KIND_CALL,
                            staged(exclude_stage, CALLEE),
                            ReferenceMembership::REFERENCE_MEMBERSHIP_EXCLUDED,
                        )
                    };
                    let excluding = analysed
                        .decide(staged(exclude_stage, DIRECT_CALL), exclude)
                        .await;

                    let response = json(&from(&analysed, DIRECT_CALL).await);
                    let found = row(&response, DIRECT_CALL, Some(CALLEE));

                    let same_fact =
                        include_as_targets == exclude_by_closure && include_stage == exclude_stage;
                    let (_, stated, excluded) = call_relation(&found);
                    if !excluded.contains(&excluding)
                        || stated.contains(&excluding)
                        || (!same_fact && !stated.contains(&stating))
                    {
                        failures.push(format!(
                            "targets={include_as_targets} closure={exclude_by_closure} \
                             include={include_stage:?} exclude={exclude_stage:?}: {found}"
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[tokio::test]
async fn a_closed_set_of_call_targets_answers_the_unknown_destination_and_excludes_the_others() {
    let analysed = Analysed::new(&register_call_image()).await;
    let register = analysed
        .decide(
            runtime(REGISTER_CALL),
            call_targets(vec![runtime(SECOND_CALLEE)], SetExtent::SET_EXTENT_CLOSED),
        )
        .await;
    let direct = analysed
        .decide(
            runtime(REGISTER_DIRECT_CALL),
            call_targets(vec![runtime(SECOND_CALLEE)], SetExtent::SET_EXTENT_CLOSED),
        )
        .await;

    let from_register = json(&from(&analysed, REGISTER_CALL).await);
    let unknown = row(&from_register, REGISTER_CALL, None);
    let asserted = row(&from_register, REGISTER_CALL, Some(SECOND_CALLEE));
    let excluded = row(
        &json(&from(&analysed, REGISTER_DIRECT_CALL).await),
        REGISTER_DIRECT_CALL,
        Some(FIRST_CALLEE),
    );

    assert_eq!(
        call_relation(&unknown),
        cited("ROW_SUPPORT_EXCLUDED_BY_CLAIM", &[], &[&register])
    );
    assert_eq!(
        call_relation(&asserted),
        cited("ROW_SUPPORT_CLAIM", &[&register], &[])
    );
    assert_eq!(
        call_relation(&excluded),
        cited("ROW_SUPPORT_EXCLUDED_BY_CLAIM", &[], &[&direct])
    );
}

#[tokio::test]
async fn switch_targets_a_user_states_are_listed_from_the_dispatch_and_to_each_target() {
    let analysed = Analysed::new(&switch_image()).await;
    let claim = analysed
        .decide(
            runtime(DISPATCH),
            switch_targets(vec![runtime(UNLISTED_CASE)], SetExtent::SET_EXTENT_OPEN),
        )
        .await;

    let listed = row(
        &json(&from(&analysed, DISPATCH).await),
        DISPATCH,
        Some(UNLISTED_CASE),
    );
    let reached = row(
        &json(&to(&analysed, UNLISTED_CASE).await),
        DISPATCH,
        Some(UNLISTED_CASE),
    );

    for found in [listed, reached] {
        assert_eq!(
            relation_of(&found, "CROSS_REFERENCE_KIND_JUMP"),
            cited("ROW_SUPPORT_CLAIM", &[&claim], &[])
        );
    }
}

#[tokio::test]
async fn a_closed_set_of_switch_targets_excludes_the_table_entries_it_leaves_out() {
    let analysed = Analysed::new(&switch_image()).await;
    let claim = analysed
        .decide(
            runtime(DISPATCH),
            switch_targets(vec![runtime(FIRST_CASE)], SetExtent::SET_EXTENT_CLOSED),
        )
        .await;

    let response = json(&from(&analysed, DISPATCH).await);
    let left_out = row(&response, DISPATCH, Some(SECOND_CASE));

    assert_eq!(
        relation_of(&left_out, "CROSS_REFERENCE_KIND_JUMP"),
        cited("ROW_SUPPORT_EXCLUDED_BY_CLAIM", &[], &[&claim])
    );
}

#[tokio::test]
async fn a_dispatch_with_a_table_is_not_also_an_unknown_jump() {
    let analysed = Analysed::new(&switch_image()).await;

    let response = json(&from(&analysed, DISPATCH).await);

    assert!(
        !mentions(&response, "REFERENCE_KIND_UNRESOLVED_JUMP"),
        "{response}"
    );
    row(&response, DISPATCH, Some(FIRST_CASE));
}

#[tokio::test]
async fn an_address_outside_the_image_lists_what_reaches_it() {
    let analysed = Analysed::new(&outside_call_image()).await;

    let response = to(&analysed, OUTSIDE).await;

    row(&json(&response), SMALL_IMAGE_TEXT_ADDRESS, Some(OUTSIDE));
}

#[tokio::test]
async fn a_claim_about_an_address_outside_the_image_is_listed_to_it() {
    let analysed = Analysed::new(&reference_image()).await;
    let claim = analysed
        .decide(
            runtime(PLAIN_RETURN),
            cross_reference(
                CrossReferenceKind::CROSS_REFERENCE_KIND_CALL,
                runtime(OUTSIDE),
                ReferenceMembership::REFERENCE_MEMBERSHIP_INCLUDED,
            ),
        )
        .await;

    let found = row(
        &json(&to(&analysed, OUTSIDE).await),
        PLAIN_RETURN,
        Some(OUTSIDE),
    );

    assert_eq!(
        call_relation(&found),
        cited("ROW_SUPPORT_CLAIM", &[&claim], &[])
    );
}

#[tokio::test]
async fn a_method_of_a_virtual_table_is_reached_from_its_slot() {
    let project = Project {
        parts: attested_metadata_native_parts(),
        ..Project::default()
    };
    let analysed = Analysed::with(&msvc_object_tables_image(), project).await;

    let response = json(&to(&analysed, 0x0040_1030).await);

    row(&response, 0x0040_2204, Some(0x0040_1030));
}

#[tokio::test]
async fn an_address_that_starts_no_decoded_instruction_does_not_answer_like_one_that_does() {
    let analysed = Analysed::new(&reference_image()).await;
    let answer = async |address| {
        let mut response = json(&from(&analysed, address).await);
        response.as_object_mut().unwrap().remove("address");
        response
    };

    let plain = answer(PLAIN_RETURN).await;

    assert_ne!(answer(SLOT_CALL + 1).await, plain);
    assert_ne!(answer(UNDECODED).await, plain);
}

/// The call relation of the row from `source` to `destination`, read from both of its ends.
async fn call_from_both_ends(
    analysed: &Analysed,
    source: u64,
    destination: u64,
) -> (String, Vec<String>, Vec<String>) {
    let listed = call_relation(&row(
        &json(&from(analysed, source).await),
        source,
        Some(destination),
    ));
    let reached = call_relation(&row(
        &json(&to(analysed, destination).await),
        source,
        Some(destination),
    ));
    assert_eq!(listed, reached);
    listed
}

/// Records as an agent that the call set of `subject` is closed on `member`.
async fn agent_closes(
    analysed: &Analysed,
    subject: StagedAddress,
    member: StagedAddress,
) -> String {
    analysed
        .decide_as(
            &llm("mcp", "alice", "test-model"),
            subject,
            call_targets(vec![member], SetExtent::SET_EXTENT_CLOSED),
        )
        .await
}

/// Publishes the native analysis of the input and selects it, so that its claims take part.
async fn select_analysis(analysed: &Analysed) {
    let client = analysis_wire::NativeAnalysisServiceClient::<LocalTransport>::new(
        analysed.harness.transport.clone(),
        Harness::config(&human("cli", "alice")),
    );
    let parameters = analysis_wire::NativeAnalysisParameters {
        input: analysed.input.clone(),
        ..Default::default()
    };
    client
        .produce_native_analysis(analysis_wire::ProduceNativeAnalysisRequest {
            parameters: parameters.clone().into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let status = client
        .get_native_analysis_status(analysis_wire::GetNativeAnalysisStatusRequest::default())
        .await
        .unwrap()
        .into_owned();
    client
        .select_native_analysis(analysis_wire::SelectNativeAnalysisRequest {
            parameters: parameters.into(),
            expected_revision: status.revision.clone(),
            ..Default::default()
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn an_agent_closing_a_call_set_contests_the_call_a_user_states() {
    for agent_stage in STAGES {
        let analysed = Analysed::new(&reference_image()).await;
        let stated = analysed
            .decide(
                runtime(DIRECT_CALL),
                cross_reference(
                    CrossReferenceKind::CROSS_REFERENCE_KIND_CALL,
                    runtime(CALLEE),
                    ReferenceMembership::REFERENCE_MEMBERSHIP_INCLUDED,
                ),
            )
            .await;
        let closing = agent_closes(
            &analysed,
            staged(agent_stage, DIRECT_CALL),
            staged(agent_stage, ELSEWHERE),
        )
        .await;

        // At the stage the analysis states its calls, the decoded call refutes the closed set where it is.
        let expected = match agent_stage {
            ImageStage::IMAGE_STAGE_FILE_IMAGE => cited("ROW_SUPPORT_CLAIM", &[&stated], &[]),
            ImageStage::IMAGE_STAGE_RUNTIME_IMAGE | ImageStage::IMAGE_STAGE_UNSPECIFIED => {
                cited("ROW_SUPPORT_CONTESTED", &[&stated], &[&closing])
            }
        };
        assert_eq!(
            call_from_both_ends(&analysed, DIRECT_CALL, CALLEE).await,
            expected,
            "{agent_stage:?}"
        );
    }
}

/// A user states the callee of a register call and an agent closes its set on another one.
#[tokio::test]
async fn an_agent_closing_a_call_set_contests_the_callee_a_user_states_at_another_stage() {
    let analysed = Analysed::new(&register_call_image()).await;
    let stated = analysed
        .decide(
            runtime(REGISTER_CALL),
            call_targets(vec![runtime(FIRST_CALLEE)], SetExtent::SET_EXTENT_OPEN),
        )
        .await;
    let closing = agent_closes(&analysed, file(REGISTER_CALL), file(SECOND_CALLEE)).await;

    assert_eq!(
        call_from_both_ends(&analysed, REGISTER_CALL, FIRST_CALLEE).await,
        (
            "ROW_SUPPORT_CONTESTED".to_owned(),
            vec![stated],
            vec![closing]
        )
    );
}

/// The analysis states its call at the file stage, where the resolver itself refutes a set closed there.
#[tokio::test]
async fn an_agent_closing_a_call_set_does_not_exclude_the_call_the_analysis_proves() {
    for agent_stage in STAGES {
        let analysed = Analysed::new(&reference_image()).await;
        select_analysis(&analysed).await;
        let closing = agent_closes(
            &analysed,
            staged(agent_stage, DIRECT_CALL),
            staged(agent_stage, ELSEWHERE),
        )
        .await;

        let (support, proofs, excluding) =
            call_from_both_ends(&analysed, DIRECT_CALL, CALLEE).await;

        let (expected, excluders) = match agent_stage {
            ImageStage::IMAGE_STAGE_FILE_IMAGE => ("ROW_SUPPORT_CLAIM", Vec::new()),
            ImageStage::IMAGE_STAGE_RUNTIME_IMAGE | ImageStage::IMAGE_STAGE_UNSPECIFIED => {
                ("ROW_SUPPORT_CONTESTED", vec![closing.clone()])
            }
        };
        assert_eq!(support, expected, "{agent_stage:?}");
        assert!(!proofs.is_empty(), "{agent_stage:?}");
        assert!(!proofs.contains(&closing), "{agent_stage:?}");
        assert_eq!(excluding, excluders, "{agent_stage:?}");
    }
}

#[tokio::test]
async fn a_user_closing_a_call_set_excludes_the_call_the_analysis_proves() {
    for stage in STAGES {
        let analysed = Analysed::new(&reference_image()).await;
        select_analysis(&analysed).await;
        let closing = analysed
            .decide(
                staged(stage, DIRECT_CALL),
                call_targets(vec![staged(stage, ELSEWHERE)], SetExtent::SET_EXTENT_CLOSED),
            )
            .await;

        let (support, _, excluding) = call_from_both_ends(&analysed, DIRECT_CALL, CALLEE).await;

        assert_eq!(support, "ROW_SUPPORT_EXCLUDED_BY_CLAIM", "{stage:?}");
        assert_eq!(excluding, [closing], "{stage:?}");
    }
}

/// The support and the excluding claims of a call, without the claims of a selected analysis.
fn exclusion_of(found: (String, Vec<String>, Vec<String>)) -> (bool, bool, Vec<String>) {
    let (support, _, excluding) = found;
    (
        support == "ROW_SUPPORT_EXCLUDED_BY_CLAIM",
        support == "ROW_SUPPORT_CONTESTED",
        excluding,
    )
}

#[tokio::test]
async fn an_exclusion_of_a_decoded_call_does_the_same_with_and_without_the_selected_analysis() {
    for selected in [false, true] {
        for stage in STAGES {
            let analysed = Analysed::new(&reference_image()).await;
            if selected {
                select_analysis(&analysed).await;
            }
            let by_agent = agent_closes(
                &analysed,
                staged(stage, DIRECT_CALL),
                staged(stage, ELSEWHERE),
            )
            .await;
            let after_agent =
                exclusion_of(call_from_both_ends(&analysed, DIRECT_CALL, CALLEE).await);
            let by_user = analysed
                .decide(
                    staged(stage, DIRECT_CALL),
                    call_targets(vec![staged(stage, ELSEWHERE)], SetExtent::SET_EXTENT_CLOSED),
                )
                .await;
            let (excluded, _, excluding) =
                exclusion_of(call_from_both_ends(&analysed, DIRECT_CALL, CALLEE).await);

            let expected = match stage {
                ImageStage::IMAGE_STAGE_FILE_IMAGE => (false, false, Vec::new()),
                ImageStage::IMAGE_STAGE_RUNTIME_IMAGE | ImageStage::IMAGE_STAGE_UNSPECIFIED => {
                    (false, true, vec![by_agent])
                }
            };
            assert_eq!(after_agent, expected, "selected={selected} {stage:?}");
            assert!(excluded, "selected={selected} {stage:?}");
            assert!(
                excluding.contains(&by_user),
                "selected={selected} {stage:?}"
            );
        }
    }
}

/// A human ranks a model above a proof for call targets: the resolver still keeps a proven target.
#[tokio::test]
async fn an_agent_ranked_above_proofs_does_not_exclude_a_proven_call() {
    let analysed = Analysed::new(&reference_image()).await;
    select_analysis(&analysed).await;
    let ranking = KindPolicy::builder()
        .combiner(Policy::default().base(FactKind::CallTargets).combiner())
        .ranking(vec![
            RankEntry::any(SourceClass::LlmDecision),
            RankEntry::any(SourceClass::BinaryDerivedProof),
        ])
        .build();
    analysed
        .harness
        .annotation(&human("cli", "alice"))
        .override_arbitration_policy(OverrideArbitrationPolicyRequest {
            target: PolicyMapping::target(OverrideTarget::Kind {
                kind: FactKind::CallTargets,
            })
            .into(),
            policy: PolicyMapping::kind_policy(&ranking).into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let closing = agent_closes(&analysed, runtime(DIRECT_CALL), runtime(ELSEWHERE)).await;

    let (support, _, excluding) = call_from_both_ends(&analysed, DIRECT_CALL, CALLEE).await;

    assert_eq!(support, "ROW_SUPPORT_CONTESTED");
    assert_eq!(excluding, [closing]);
}
