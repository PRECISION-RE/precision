use precision_attribution::{
    AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, ModelName,
    TrackedAttribution, TrackingLevel,
};
use precision_claims::{
    Claim, ClaimContent, EvidenceClass, EvidenceDetail, FactValue, ImageAnchor, NameRole, Producer,
    ProducerName, ProducerVersion, SourceClass, SymbolName,
};

use super::inputs::element;

/// Independent SHA-256 identifier of [`golden_claim`].
/// Text is length-prefixed; integers and digests have fixed widths.
pub(crate) const GOLDEN_CLAIM_ID: &str =
    "bb608cba83d6c1aa791505d70ea0e7f9dbed58c7a5b8ad781287dc26a8dfb096";

/// Independent SHA-256 encoding with a distinct source image appended to the claim fields.
pub(crate) const ANCHORED_GOLDEN_CLAIM_ID: &str =
    "7d059895167f6c932c052d5d5aa6b086ca6037686aefe2c4357884918c29e476";

/// Complete fixture of the unanchored literal identity vector.
pub(crate) fn golden_claim() -> Claim {
    golden_claim_with_anchor(None)
}

/// Literal identity fixture with an optional source-image binding.
pub(crate) fn golden_claim_with_anchor(anchor: Option<ImageAnchor>) -> Claim {
    let record = AttributionRecord::builder()
        .client(ClientName::new("cli").unwrap())
        .author(AuthorName::new("someone").unwrap())
        .build();
    identity_claim(
        "WinMain",
        TrackingLevel::Minimal.project(&record),
        None,
        anchor,
    )
}

fn identity_claim(
    name: &str,
    attribution: TrackedAttribution,
    detail: Option<EvidenceDetail>,
    anchor: Option<ImageAnchor>,
) -> Claim {
    let content = ClaimContent::builder()
        .bounds(&precision_resource_bounds::ResourceBounds::default())
        .element(element(0x1000))
        .value(FactValue::Name {
            name: SymbolName::new(name).unwrap(),
            role: NameRole::Primary,
        })
        .source(SourceClass::DebugInformation)
        .producer(
            Producer::builder()
                .name(ProducerName::new("pdb-import").unwrap())
                .version(ProducerVersion::new("1.0.0").unwrap())
                .build(),
        )
        .attribution(attribution)
        .evidence(EvidenceClass::Exact)
        .maybe_anchor(anchor)
        .maybe_detail(detail)
        .build()
        .unwrap();
    Claim::new(content)
}

/// Complete Unicode attribution fixtures with independently encoded literal identities.
pub(crate) fn unicode_claims() -> Vec<(Claim, &'static str)> {
    [
        (
            TrackingLevel::Minimal,
            None,
            "f7692cc3da21345f6fcb09ac8aec2222b78e808abaa71b7252372d6c7563d82f",
        ),
        (
            TrackingLevel::Reduced,
            None,
            "094bb1bca5fb7af316f42f2274a4f3153203aa83666f888dcf83d213868f978c",
        ),
        (
            TrackingLevel::Complete,
            None,
            "d6ad15513fab393070f48b29b4cc793af54ba8e4735607f4588d571d2b783b25",
        ),
        (
            TrackingLevel::Complete,
            Some(LlmParticipation::new(None, DecisionOrigin::Human)),
            "6a9c013d940b582a341a72043d0d76b795ad57cb6e58a6c5aed678ac585247b4",
        ),
        (
            TrackingLevel::Complete,
            Some(LlmParticipation::new(
                Some(ModelName::new("modèle-𐐀-\"\\").unwrap()),
                DecisionOrigin::Llm,
            )),
            "373d34592da56248d8d06a4915f626a63fd2c9850a61426580b4ee0526f11fb6",
        ),
    ]
    .into_iter()
    .map(|(level, llm, expected)| {
        let builder = AttributionRecord::builder()
            .client(ClientName::new("cli-é-𐐀").unwrap())
            .author(AuthorName::new("auteur-é-𐐀").unwrap());
        let record = match llm {
            Some(llm) => builder.llm(llm).build(),
            None => builder.build(),
        };
        let claim = identity_claim(
            "Entrée-𐐀-\"\\",
            level.project(&record),
            Some(EvidenceDetail::new("preuve-é-𐐀-\"\\").unwrap()),
            None,
        );
        (claim, expected)
    })
    .collect()
}

/// Every independent complete identity vector, including source binding and Unicode attribution.
pub(crate) fn identity_claims() -> Vec<(Claim, &'static str)> {
    let mut claims = vec![(golden_claim(), GOLDEN_CLAIM_ID)];
    claims.push((
        golden_claim_with_anchor(Some(
            ImageAnchor::builder()
                .input(super::inputs::other_input())
                .stage(precision_binary_model::ImageStage::FileImage)
                .build(),
        )),
        ANCHORED_GOLDEN_CLAIM_ID,
    ));
    claims.extend(unicode_claims());
    claims
}
