use crate::common::conflict_review;
use precision_attribution::TrackingLevel;
use precision_claims::{
    Combiner, Conflict, ConflictAcknowledgement, ConflictOutcome, KindPolicy, RankEntry,
    SourceClass,
};
use precision_project_format::{ConflictReviewRevision, ExaminedTerm};

fn inline_mut(
    entry: &mut precision_claims::ExaminedNamespaceEntry,
) -> &mut precision_claims::ExaminedNamespace {
    let precision_claims::ExaminedNamespaceEntry::Inline(examined) = entry else {
        panic!("the fixture holds inline entries");
    };
    examined
}

#[test]
fn exact_review_tokens_exclude_reviewers_but_retain_policy_and_evidence() {
    let first = conflict_review(0x1000, "alice", TrackingLevel::Complete);
    let second = conflict_review(0x1000, "bob", TrackingLevel::Minimal);
    let revision = ConflictReviewRevision::of_acknowledgement(&first).unwrap();
    assert_eq!(
        revision,
        ConflictReviewRevision::of_acknowledgement(&second).unwrap()
    );
    assert_eq!(
        revision,
        ConflictReviewRevision::of_evidence(first.conflict(), first.policy(), first.claims())
            .unwrap()
    );
    let changed_policy = KindPolicy::builder()
        .combiner(Combiner::PrimaryWithAliases)
        .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic)])
        .build();
    let changed = ConflictAcknowledgement::builder()
        .conflict(first.conflict().clone())
        .policy(changed_policy)
        .claims(first.claims().to_vec())
        .reviewed_by(first.reviewed_by().clone())
        .build()
        .unwrap();
    assert_ne!(
        revision,
        ConflictReviewRevision::of_acknowledgement(&changed).unwrap()
    );
    let conflict = Conflict::builder()
        .id(first.conflict().id())
        .fact(first.conflict().fact())
        .category(first.conflict().category())
        .claims(first.conflict().claims().to_vec())
        .outcome(ConflictOutcome::Chosen {
            claims: vec![first.claims()[0].id()],
        })
        .build();
    assert_eq!(conflict.id(), first.conflict().id());
    assert_ne!(
        revision,
        ConflictReviewRevision::of_evidence(&conflict, first.policy(), first.claims()).unwrap()
    );
    assert_ne!(
        revision,
        ConflictReviewRevision::of_evidence(first.conflict(), first.policy(), &first.claims()[..1])
            .unwrap()
    );
    assert_ne!(
        revision,
        ConflictReviewRevision::of_acknowledgement(&conflict_review(
            0x1008,
            "alice",
            TrackingLevel::Complete
        ))
        .unwrap()
    );
}

#[test]
fn revisions_retain_each_original_participant_and_ordered_evidence() {
    let review = conflict_review(0x1000, "alice", TrackingLevel::Complete);
    let original = ConflictReviewRevision::of_acknowledgement(&review).unwrap();
    for index in 0..review.claims().len() {
        let mut participants = review.claims().to_vec();
        participants[index] = participants[index].clone().retracted();
        assert_eq!(participants[index].id(), review.claims()[index].id());
        assert_ne!(
            original,
            ConflictReviewRevision::of_evidence(review.conflict(), review.policy(), &participants)
                .unwrap()
        );
    }
    let mut reordered = review.claims().to_vec();
    reordered.reverse();
    assert_ne!(
        original,
        ConflictReviewRevision::of_evidence(review.conflict(), review.policy(), &reordered)
            .unwrap()
    );
    assert_eq!(
        original
            .to_string()
            .parse::<ConflictReviewRevision>()
            .unwrap(),
        original
    );
}

#[test]
fn qualified_review_tokens_bind_namespace_witnesses_without_unrelated_view_epochs() {
    use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};
    use precision_claims::{
        ExaminedAnalysis, ExaminedNamespace, NamespaceId, NativeReference, ReadCertificate,
        ReadObservation, ReadSelector,
    };
    use precision_journal_model::{AnalysisRevision, Sequence};
    let review = conflict_review(0x1000, "alice", TrackingLevel::Complete);
    let revision = AnalysisRevision::builder()
        .canonical(Sequence::NONE)
        .derived(Sequence::NONE)
        .incarnation(InputIdentity::of_content(b"review-codec-store"))
        .view(InputIdentity::of_content(b"review-codec-view"))
        .build();
    let reference = NativeReference::builder()
        .input(InputIdentity::of_content(b"review-codec-input"))
        .instruction(VirtualAddress::new(1))
        .source(StageAddress::FileImage(FileOffset::new(1)))
        .target(StageAddress::FileImage(FileOffset::new(2)))
        .kind(precision_claims::CrossReferenceKind::Call)
        .bytes(vec![0xe8, 0, 0, 0, 0])
        .build();
    let examined = ExaminedAnalysis::builder()
        .revision(revision)
        .namespaces(vec![precision_claims::ExaminedNamespaceEntry::Inline(
            ExaminedNamespace::builder()
                .namespace(NamespaceId::new(InputIdentity::of_content(
                    b"review-codec-recipe",
                )))
                .read_revision(revision)
                .reads(ReadCertificate::new(Vec::new()))
                .references(vec![reference.clone()])
                .build(),
        )])
        .build();
    let identify = |analysis: &ExaminedAnalysis| {
        ConflictReviewRevision::of_analysis_evidence(
            review.conflict(),
            review.policy(),
            review.claims(),
            Some(analysis),
        )
        .unwrap()
    };
    let token = identify(&examined);
    assert_ne!(
        token,
        ConflictReviewRevision::of_acknowledgement(&review).unwrap()
    );
    let mut unrelated = examined.clone();
    unrelated.revision.canonical = Sequence::new(3);
    unrelated.revision.derived = Sequence::new(4);
    unrelated.revision.view = InputIdentity::of_content(b"unrelated-selected-view");
    assert_eq!(identify(&unrelated), token);
    let mut owner = examined.clone();
    inline_mut(&mut owner.namespaces[0]).namespace =
        NamespaceId::new(InputIdentity::of_content(b"different-recipe"));
    let mut execution = examined.clone();
    inline_mut(&mut execution.namespaces[0])
        .read_revision
        .canonical = Sequence::new(1);
    let mut reads = examined.clone();
    inline_mut(&mut reads.namespaces[0]).reads = ReadCertificate::new(vec![
        ReadObservation::builder()
            .selector(ReadSelector::Selection)
            .witness(InputIdentity::of_content(b"actual-read-witness"))
            .build(),
    ]);
    let mut bytes = examined.clone();
    inline_mut(&mut bytes.namespaces[0]).references[0] = NativeReference::builder()
        .input(reference.input())
        .instruction(reference.instruction())
        .source(reference.source())
        .target(reference.target())
        .kind(reference.kind())
        .bytes(vec![0xe8, 1, 0, 0, 0])
        .build();
    for changed in [owner, reads, bytes] {
        assert_ne!(identify(&changed), token);
    }
    // The read view is history of the review evidence (R1 change 1): its change keeps the revision.
    assert_eq!(identify(&execution), token);
    let retained = ConflictAcknowledgement::builder()
        .conflict(review.conflict().clone())
        .policy(review.policy().clone())
        .claims(review.claims().to_vec())
        .reviewed_by(review.reviewed_by().clone())
        .analysis(examined.clone())
        .build()
        .unwrap();
    assert_eq!(
        ConflictReviewRevision::of_acknowledgement(&retained).unwrap(),
        token
    );
    let stored: ConflictAcknowledgement =
        serde_json::from_slice(&serde_json::to_vec(&retained).unwrap()).unwrap();
    assert_eq!(stored.analysis(), Some(&examined));
    assert_eq!(
        ConflictReviewRevision::of_acknowledgement(&stored).unwrap(),
        token
    );
}

#[test]
fn examined_terms_order_by_semantic_key_and_identical_terms_enter_once() {
    use precision_binary_model::InputIdentity;
    use precision_claims::{EvidenceDigest, NamespaceId};
    let review = conflict_review(0x1000, "alice", TrackingLevel::Complete);
    let term = |name: &[u8], content: &[u8]| {
        ExaminedTerm::current(
            NamespaceId::new(InputIdentity::of_content(name)),
            EvidenceDigest::new(InputIdentity::of_content(content)),
        )
    };
    let identify = |terms: Vec<ExaminedTerm>| {
        ConflictReviewRevision::of_examined_terms(
            review.conflict(),
            review.policy(),
            review.claims(),
            terms,
        )
        .unwrap()
    };
    let first = term(b"namespace-a", b"content-a");
    let second = term(b"namespace-b", b"content-b");
    let forward = identify(vec![first.clone(), second.clone()]);
    assert_eq!(
        forward,
        identify(vec![second.clone(), first.clone(), first.clone()])
    );
    assert_ne!(forward, identify(vec![first.clone()]));
    assert_ne!(
        forward,
        identify(vec![term(b"namespace-a", b"other-content"), second])
    );
}

#[test]
fn a_legacy_inline_namespace_never_stands_for_a_current_evidence_term() {
    use precision_binary_model::InputIdentity;
    use precision_claims::{
        EvidenceDigest, ExaminedAnalysis, ExaminedNamespace, NamespaceId, ReadCertificate,
    };
    use precision_journal_model::{AnalysisRevision, Sequence};
    let review = conflict_review(0x1000, "alice", TrackingLevel::Complete);
    let namespace = NamespaceId::new(InputIdentity::of_content(b"legacy-namespace"));
    let revision = AnalysisRevision::builder()
        .canonical(Sequence::NONE)
        .derived(Sequence::NONE)
        .incarnation(InputIdentity::of_content(b"legacy-store"))
        .view(InputIdentity::of_content(b"legacy-view"))
        .build();
    let examined = ExaminedAnalysis::builder()
        .revision(revision)
        .namespaces(vec![precision_claims::ExaminedNamespaceEntry::Inline(
            ExaminedNamespace::builder()
                .namespace(namespace)
                .read_revision(revision)
                .reads(ReadCertificate::new(Vec::new()))
                .references(Vec::new())
                .build(),
        )])
        .build();
    let legacy = ConflictReviewRevision::of_analysis_evidence(
        review.conflict(),
        review.policy(),
        review.claims(),
        Some(&examined),
    )
    .unwrap();
    for digest in [b"legacy-content".as_slice(), b"other-content".as_slice()] {
        let current = ConflictReviewRevision::of_examined_terms(
            review.conflict(),
            review.policy(),
            review.claims(),
            [ExaminedTerm::current(
                namespace,
                EvidenceDigest::new(InputIdentity::of_content(digest)),
            )],
        )
        .unwrap();
        assert_ne!(legacy, current);
    }
}
