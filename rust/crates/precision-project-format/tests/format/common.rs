//! Builders shared by the integration tests of the project format.

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    AnalysisRequest, Claim, ClaimContent, Element, EvidenceClass, FactValue, NameRole, NamespaceId,
    Policy, Producer, ProducerName, ProducerVersion, SelectedAnalysis, SourceClass, SymbolName,
};
use precision_project_format::{
    ClaimState, EntityFile, EntityPath, MergeEvidence, MergeProvenance, MergeRecord,
    MergeResolution, MergeReview, MergeReviewError,
};
use precision_version_control::RevisionId;

/// Complete reviewer identity for immutable merge review fixtures.
pub(crate) fn review_attribution(author: &str) -> AttributionRecord {
    AttributionRecord::builder()
        .client(ClientName::new("review-client").unwrap())
        .author(AuthorName::new(author).unwrap())
        .build()
}

/// Checked immutable review with its original complete attribution.
pub(crate) fn merge_review(
    record: MergeRecord,
    author: &str,
    resolution: Option<MergeResolution>,
) -> Result<MergeReview, MergeReviewError> {
    MergeReview::builder()
        .record(record)
        .reviewed_by(TrackingLevel::Complete.project(&review_attribution(author)))
        .maybe_resolution(resolution)
        .bounds(&precision_resource_bounds::ResourceBounds::default())
        .build()
}

/// Valid policy with one alternate source ranking.
pub(crate) fn divergent_policy(position: usize) -> Policy {
    let mut value = serde_json::to_value(Policy::default()).unwrap();
    value["names"]["ranking"]
        .as_array_mut()
        .unwrap()
        .swap(0, position);
    serde_json::from_value(value).unwrap()
}

/// Checked metadata for one merge with original parent order.
pub(crate) fn merge_provenance(merge: char) -> MergeProvenance {
    MergeProvenance::builder()
        .merge(RevisionId::new(merge.to_string().repeat(40)).unwrap())
        .parents(vec![
            RevisionId::new("a".repeat(40)).unwrap(),
            RevisionId::new("b".repeat(40)).unwrap(),
        ])
        .recompute_version(ProducerVersion::new("0.0.21").unwrap())
        .build()
}

/// Canonical deletion-versus-status-change evidence for one entity.
pub(crate) fn merge_record(address: u64, provenance: Vec<MergeProvenance>) -> MergeRecord {
    MergeRecord::builder()
        .merge(MergeEvidence::ClaimDeletion {
            element: element(address),
            claim: numbered_claim(address, 0).id(),
            base: ClaimState::Active,
            kept: ClaimState::Retracted,
        })
        .provenance(provenance)
        .bounds(&precision_resource_bounds::ResourceBounds::default())
        .build()
        .unwrap()
}

/// Exact attributed recipe selection for canonical persistence and merge tests.
pub(crate) fn selected_analysis(recipe: &[u8], author: &str) -> SelectedAnalysis {
    selected_analysis_with_minimum(recipe, author, 4)
}

/// Attributed recipe selection whose request carries an explicit string minimum.
/// Two selections of one recipe with different requests conflict; two attributions of one request merge.
pub(crate) fn selected_analysis_with_minimum(
    recipe: &[u8],
    author: &str,
    minimum: u32,
) -> SelectedAnalysis {
    SelectedAnalysis::builder()
        .namespace(NamespaceId::new(InputIdentity::of_content(recipe)))
        .request(
            AnalysisRequest::builder()
                .input(InputIdentity::of_content(b"original binary"))
                .producer(
                    Producer::builder()
                        .name(ProducerName::new("native-reference-fixture").unwrap())
                        .version(ProducerVersion::new("1.0.0").unwrap())
                        .build(),
                )
                .additional_entries(vec![])
                .minimum_string_characters(minimum)
                .build(),
        )
        .selected_by(
            TrackingLevel::Complete.project(
                &AttributionRecord::builder()
                    .client(ClientName::new("fixture-client").unwrap())
                    .author(AuthorName::new(author).unwrap())
                    .build(),
            ),
        )
        .build()
}

/// The input the tests analyse.
pub(crate) fn input() -> InputIdentity {
    InputIdentity::of_content(b"the image")
}

/// The element at `address` of the input the tests analyse.
pub(crate) fn element(address: u64) -> Element {
    element_of(input(), address)
}

/// The element at `address` of `input`.
pub(crate) fn element_of(input: InputIdentity, address: u64) -> Element {
    Element::new(
        input,
        StageAddress::RuntimeImage(VirtualAddress::new(address)),
    )
}

/// Active claim of `source` naming the element at `address` of the input the tests analyse `name`, made by `author`.
pub(crate) fn name_claim(address: u64, name: &str, source: SourceClass, author: &str) -> Claim {
    name_claim_on(input(), address, name, source, author)
}

/// Active claim of `source` naming the element at `address` of `input` `name`, made by `author`.
pub(crate) fn name_claim_on(
    input: InputIdentity,
    address: u64,
    name: &str,
    source: SourceClass,
    author: &str,
) -> Claim {
    let record = AttributionRecord::builder()
        .client(ClientName::new("test").unwrap())
        .author(AuthorName::new(author).unwrap())
        .build();
    let content = ClaimContent::builder()
        .bounds(&precision_resource_bounds::ResourceBounds::default())
        .element(element_of(input, address))
        .value(FactValue::Name {
            name: SymbolName::new(name).unwrap(),
            role: NameRole::Primary,
        })
        .source(source)
        .producer(
            Producer::builder()
                .name(ProducerName::new("test-producer").unwrap())
                .version(ProducerVersion::new("1.0.0").unwrap())
                .build(),
        )
        .attribution(TrackingLevel::Complete.project(&record))
        .evidence(EvidenceClass::Exact)
        .build()
        .unwrap();
    Claim::new(content)
}

/// A distinct claim about the element at `address` for each `index`.
pub(crate) fn numbered_claim(address: u64, index: usize) -> Claim {
    name_claim(
        address,
        &format!("name_{index}"),
        SourceClass::AnalysisHeuristic,
        "author",
    )
}

pub(crate) fn entity_with(address: u64, count: usize) -> EntityFile {
    EntityFile::builder()
        .element(element(address))
        .claims((0..count).map(|index| numbered_claim(address, index)))
        .build()
        .unwrap()
}

pub(crate) fn path_of(address: u64) -> String {
    EntityPath::for_element(element(address)).relative_path()
}

/// Complete primary-name conflict review at the requested retained tracking level.
pub(crate) fn conflict_review(
    address: u64,
    author: &str,
    level: TrackingLevel,
) -> precision_claims::ConflictAcknowledgement {
    let mut claims = vec![
        name_claim(address, "first", SourceClass::AnalysisHeuristic, "producer"),
        name_claim(
            address,
            "second",
            SourceClass::AnalysisHeuristic,
            "producer",
        ),
    ];
    claims.sort_unstable_by_key(Claim::id);
    let policy = precision_claims::Policy::default();
    let resolution = precision_claims::resolve(&claims, &policy, &[input()]);
    let conflict = resolution.conflicts()[0].clone();
    let record = AttributionRecord::builder()
        .client(ClientName::new("test").unwrap())
        .author(AuthorName::new(author).unwrap())
        .build();
    precision_claims::ConflictAcknowledgement::builder()
        .policy(policy.for_fact(&conflict.fact()).clone())
        .conflict(conflict)
        .claims(claims)
        .reviewed_by(level.project(&record))
        .build()
        .unwrap()
}
