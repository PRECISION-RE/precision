use std::collections::BTreeSet;

use precision_binary_model::{StageAddress, VirtualAddress};
use precision_claims::{ClaimId, CrossReferenceKind};

use super::{claimed_kind, relations};
use crate::query::overlay::{ClaimOverlay, ReferenceStatements, ReportStanding};
use crate::query::report_index::ReportReference;
use crate::query::{ReferenceKind, RelationSupport, RowSupport};

fn claim(text: &str) -> ClaimId {
    text.repeat(32).parse().unwrap()
}

const fn ends() -> (StageAddress, Option<StageAddress>) {
    (
        StageAddress::RuntimeImage(VirtualAddress::new(0x10)),
        Some(StageAddress::RuntimeImage(VirtualAddress::new(0x900))),
    )
}

/// The report row of a call through a slot and its memory operand.
const fn slot_call() -> ReportReference {
    ReportReference {
        source: VirtualAddress::new(0x10),
        destination: Some(VirtualAddress::new(0x900)),
        transfer: Some(ReferenceKind::CallThroughSlot),
        data: Some(ReferenceKind::DataMemory),
    }
}

/// Statements about one relation: the claims stating, excluding and disagreeing.
fn statements(
    relation: CrossReferenceKind,
    stating: &[&str],
    excluding: &[&str],
    contested: &[&str],
) -> ReferenceStatements {
    let claims =
        |texts: &[&str]| -> BTreeSet<ClaimId> { texts.iter().map(|&text| claim(text)).collect() };
    let mut statements = ReferenceStatements::default();
    let found = statements.relations.entry(relation).or_default();
    found.stating = claims(stating);
    found.excluding = claims(excluding);
    found.contested = claims(contested);
    statements
}

fn support(
    relation: CrossReferenceKind,
    support: RowSupport,
    claims: &[&str],
    excluding: &[&str],
) -> RelationSupport {
    RelationSupport {
        relation,
        support,
        claims: claims.iter().map(|&text| claim(text)).collect(),
        excluding_claims: excluding.iter().map(|&text| claim(text)).collect(),
    }
}

const CALL_CANDIDATE: (CrossReferenceKind, RowSupport) =
    (CrossReferenceKind::Call, RowSupport::ReportCandidate);

#[test]
fn every_relation_of_a_row_no_claim_names_is_a_report_candidate() {
    let found = relations(&ClaimOverlay::default(), ends(), Some(slot_call()), None);

    assert_eq!(
        found,
        [
            support(CALL_CANDIDATE.0, CALL_CANDIDATE.1, &[], &[]),
            support(
                CrossReferenceKind::Data,
                RowSupport::ReportCandidate,
                &[],
                &[]
            ),
        ]
    );
}

/// An overlay where each first claim of `pairs` outranks its second.
fn ranked(pairs: &[(&str, &str)]) -> ClaimOverlay {
    let mut overlay = ClaimOverlay::default();
    overlay.outranking = pairs
        .iter()
        .map(|&(excluding, stating)| (claim(excluding), claim(stating)))
        .collect();
    overlay
}

/// The call relation of the statements `stated` under `overlay`.
fn decided(overlay: &ClaimOverlay, stated: &ReferenceStatements) -> Vec<RelationSupport> {
    relations(overlay, ends(), None, Some(stated))
}

#[test]
fn an_exclusion_that_outranks_every_statement_excludes_the_relation_and_both_are_cited() {
    let mut stated = statements(CrossReferenceKind::Call, &["aa"], &["bb", "dd"], &["cc"]);
    stated
        .relations
        .entry(CrossReferenceKind::Call)
        .or_default()
        .tied_inclusions
        .insert(claim("cc"));

    let found = decided(&ranked(&[("dd", "aa"), ("dd", "cc")]), &stated);

    assert_eq!(
        found,
        [support(
            CrossReferenceKind::Call,
            RowSupport::Excluded,
            &["aa", "cc"],
            &["bb", "dd"]
        )]
    );
}

#[test]
fn an_exclusion_that_does_not_outrank_a_statement_contests_the_relation_and_both_are_cited() {
    let stated = statements(CrossReferenceKind::Call, &["aa", "cc"], &["bb"], &[]);

    let found = decided(&ranked(&[("bb", "aa")]), &stated);

    assert_eq!(
        found,
        [support(
            CrossReferenceKind::Call,
            RowSupport::Contested,
            &["aa", "cc"],
            &["bb"]
        )]
    );
}

#[test]
fn an_exclusion_of_a_relation_no_claim_states_excludes_it() {
    let stated = statements(CrossReferenceKind::Call, &[], &["bb"], &[]);

    let found = decided(&ClaimOverlay::default(), &stated);

    assert_eq!(
        found,
        [support(
            CrossReferenceKind::Call,
            RowSupport::Excluded,
            &[],
            &["bb"]
        )]
    );
}

#[test]
fn a_statement_of_one_relation_leaves_the_others_as_the_report_states_them() {
    let stated = statements(CrossReferenceKind::Data, &["aa"], &[], &[]);

    let found = relations(
        &ClaimOverlay::default(),
        ends(),
        Some(slot_call()),
        Some(&stated),
    );

    assert_eq!(
        found,
        [
            support(CALL_CANDIDATE.0, CALL_CANDIDATE.1, &[], &[]),
            support(CrossReferenceKind::Data, RowSupport::Claimed, &["aa"], &[]),
        ]
    );
}

#[test]
fn claims_that_disagree_contest_their_relation() {
    let stated = statements(CrossReferenceKind::Jump, &[], &[], &["aa", "bb"]);

    let found = relations(&ClaimOverlay::default(), ends(), None, Some(&stated));

    assert_eq!(
        found,
        [support(
            CrossReferenceKind::Jump,
            RowSupport::Contested,
            &["aa", "bb"],
            &[]
        )]
    );
}

#[test]
fn a_row_only_claims_record_takes_its_kind_from_their_statements() {
    let mut stated = statements(CrossReferenceKind::Data, &[], &[], &["aa"]);
    stated
        .relations
        .entry(CrossReferenceKind::Call)
        .or_default()
        .excluding
        .insert(claim("bb"));
    assert_eq!(claimed_kind(&stated), Some(ReferenceKind::Data));

    stated.switch_case = true;
    assert_eq!(claimed_kind(&stated), Some(ReferenceKind::SwitchCase));
    assert_eq!(claimed_kind(&ReferenceStatements::default()), None);
}

/// The report row of a direct call.
const fn direct_call() -> ReportReference {
    ReportReference {
        source: VirtualAddress::new(0x10),
        destination: Some(VirtualAddress::new(0x900)),
        transfer: Some(ReferenceKind::Call),
        data: None,
    }
}

#[test]
fn an_exclusion_of_a_decoded_direct_call_follows_how_it_stands_against_the_call() {
    let stated = statements(CrossReferenceKind::Call, &[], &["bb"], &[]);
    let found = |standing| {
        let mut overlay = ClaimOverlay::default();
        overlay.against_report.insert(claim("bb"), standing);
        relations(&overlay, ends(), Some(direct_call()), Some(&stated))
    };

    assert_eq!(
        found(ReportStanding::Excludes),
        [support(
            CrossReferenceKind::Call,
            RowSupport::Excluded,
            &[],
            &["bb"]
        )]
    );
    assert_eq!(
        found(ReportStanding::Contests),
        [support(
            CrossReferenceKind::Call,
            RowSupport::Contested,
            &[],
            &["bb"]
        )]
    );
    assert_eq!(
        found(ReportStanding::Refuted),
        [support(
            CrossReferenceKind::Call,
            RowSupport::ReportCandidate,
            &[],
            &[]
        )]
    );
}
