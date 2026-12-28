//! Builders shared by the integration tests of the claim model.

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
use precision_binary_model::{
    FileOffset, ImageStage, InputIdentity, StageAddress, StageRange, VirtualAddress,
};
use precision_claims::{
    Claim, ClaimContent, ClaimDecision, CommentText, Element, EvidenceClass, FactKey, FactKind,
    FactValue, FunctionBody, ImageAnchor, NameRole, Producer, ProducerName, ProducerVersion,
    SourceClass, SymbolName,
};

use crate::claim_fixtures::inputs::{current_input, element};

pub(crate) fn name_slot(address: u64) -> FactKey {
    FactKey::builder()
        .element(element(address))
        .kind(FactKind::Name)
        .build()
}

pub(crate) fn comment_slot(address: u64) -> FactKey {
    FactKey::builder()
        .element(element(address))
        .kind(FactKind::Comment)
        .build()
}

pub(crate) fn symbol(name: &str) -> SymbolName {
    SymbolName::new(name).expect("a valid symbol name")
}

pub(crate) fn primary(name: &str) -> FactValue {
    FactValue::Name {
        name: symbol(name),
        role: NameRole::Primary,
    }
}

pub(crate) fn alias(name: &str) -> FactValue {
    FactValue::Name {
        name: symbol(name),
        role: NameRole::Alias,
    }
}

pub(crate) fn comment(text: &str) -> FactValue {
    FactValue::Comment {
        text: CommentText::new(text).expect("a valid comment"),
    }
}

/// Description of a claim, completed with the builder methods.
#[derive(Debug, Clone)]
pub(crate) struct Spec {
    address: u64,
    value: FactValue,
    source: SourceClass,
    evidence: EvidenceClass,
    input: InputIdentity,
    stage: ImageStage,
    anchor: Option<ImageAnchor>,
    author: String,
    retracted: bool,
    decision: Option<ClaimDecision>,
    dependencies: Vec<FactKey>,
}

impl Spec {
    /// Active claim of the class `source` about the element at `address` of the input being analysed.
    pub(crate) fn new(address: u64, value: FactValue, source: SourceClass) -> Self {
        Self {
            address,
            value,
            source,
            evidence: EvidenceClass::Exact,
            input: current_input(),
            stage: ImageStage::RuntimeImage,
            anchor: None,
            author: "author".to_owned(),
            retracted: false,
            decision: None,
            dependencies: Vec::new(),
        }
    }

    pub(crate) fn evidence(mut self, evidence: EvidenceClass) -> Self {
        self.evidence = evidence;
        self
    }

    pub(crate) fn on(mut self, input: InputIdentity) -> Self {
        self.input = input;
        self
    }

    pub(crate) fn anchor(mut self, anchor: ImageAnchor) -> Self {
        self.anchor = Some(anchor);
        self
    }

    pub(crate) fn in_stage(mut self, stage: ImageStage) -> Self {
        self.stage = stage;
        self
    }

    pub(crate) fn by(mut self, author: &str) -> Self {
        author.clone_into(&mut self.author);
        self
    }

    pub(crate) fn retracted(mut self) -> Self {
        self.retracted = true;
        self
    }

    pub(crate) fn decision(mut self, decision: ClaimDecision) -> Self {
        self.decision = Some(decision);
        self
    }

    pub(crate) fn dependencies(mut self, dependencies: Vec<FactKey>) -> Self {
        self.dependencies = dependencies;
        self
    }

    pub(crate) fn build(&self) -> Claim {
        let record = AttributionRecord::builder()
            .client(ClientName::new("test").expect("a valid client"))
            .author(AuthorName::new(self.author.as_str()).expect("a valid author"))
            .build();
        let address = match self.stage {
            ImageStage::FileImage => StageAddress::FileImage(FileOffset::new(self.address)),
            ImageStage::RuntimeImage => {
                StageAddress::RuntimeImage(VirtualAddress::new(self.address))
            }
        };
        let content = ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(Element::new(self.input, address))
            .value(self.value.clone())
            .source(self.source)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test-producer").expect("a valid producer"))
                    .version(ProducerVersion::new("1.0.0").expect("a valid version"))
                    .build(),
            )
            .attribution(TrackingLevel::Complete.project(&record))
            .evidence(self.evidence)
            .maybe_anchor(self.anchor)
            .maybe_decision(self.decision.clone())
            .dependencies(self.dependencies.clone())
            .build()
            .expect("a valid claim content");
        let claim = Claim::new(content);
        if self.retracted {
            claim.retracted()
        } else {
            claim
        }
    }
}

/// Shorthand for a built claim.
pub(crate) fn claim(address: u64, value: FactValue, source: SourceClass) -> Claim {
    Spec::new(address, value, source).build()
}

/// Discontiguous runtime-image coverage from explicit start and length pairs.
pub(crate) fn runtime_body(ranges: &[(u64, u64)]) -> FunctionBody {
    FunctionBody::new(
        ranges
            .iter()
            .map(|&(start, length)| {
                StageRange::new(
                    StageAddress::RuntimeImage(VirtualAddress::new(start)),
                    length,
                )
                .unwrap()
            })
            .collect(),
    )
    .unwrap()
}
