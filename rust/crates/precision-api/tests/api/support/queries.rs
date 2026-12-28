//! An analysed image under an attested project, its query client and the decisions of a user about it.

use std::sync::Arc;

use connectrpc::ConnectError;
use precision_attribution::AttributionRecord;
use precision_clock::{Clock, SystemClock};
use precision_contract::precision::analysis::v1::{AnalyzeStaticRequest, LoadInputRequest};
use precision_contract::precision::annotation::v1::{
    ClaimValue, CrossReferenceKind, DecideFactRequest, FunctionBodyAssertion, ReferenceAssertion,
    ReferenceMembership, ReturnBehavior, SetExtent, SubjectRef, TargetSetAssertion, claim_value,
    subject_ref,
};
use precision_contract::precision::location::v1::{
    ElementRef, ImageStage, StagedAddress, StagedRange,
};
use precision_contract::precision::query::v1::{QueriedAddress, QueryServiceClient};
use precision_fixtures::{
    ProjectDirectory, SMALL_IMAGE_CODE_FILE_OFFSET, SMALL_IMAGE_TEXT_ADDRESS,
};
use precision_operations::{AnalysisParts, OperationsConfig};
use precision_resource_bounds::ResourceBounds;
use precision_transport::LocalTransport;
use serde::Serialize;

use super::{Harness, attested_native_parts, human};

/// A project whose native parts are attested, so its analysis stores a report, with one input analysed.
pub(crate) struct Analysed {
    pub(crate) harness: Harness,
    pub(crate) input: String,
}

/// How one analysed project is configured.
pub(crate) struct Project {
    pub(crate) bounds: ResourceBounds,
    pub(crate) parts: AnalysisParts,
    pub(crate) clock: Arc<dyn Clock>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            bounds: ResourceBounds::default(),
            parts: attested_native_parts(),
            clock: Arc::new(SystemClock),
        }
    }
}

impl Analysed {
    /// `image` loaded and analysed in a new project configured as `project`.
    pub(crate) async fn with(image: &[u8], project: Project) -> Self {
        let harness = Harness::open_directory_on(
            ProjectDirectory::new(),
            OperationsConfig::builder().bounds(project.bounds).build(),
            project.parts,
            project.clock,
        );
        let who = human("cli", "alice");
        let path = harness.directory.root().join("queried.exe");
        std::fs::write(&path, image).unwrap();
        let input = harness
            .analysis(&who)
            .load_input(LoadInputRequest {
                path: path.to_str().unwrap().to_owned(),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned()
            .input;
        let analysed = Self { harness, input };
        analysed.analyse(None).await;
        analysed
    }

    pub(crate) async fn new(image: &[u8]) -> Self {
        Self::with(image, Project::default()).await
    }

    /// Runs the analysis whose report the queries of `minimum_string_characters` answer from.
    pub(crate) async fn analyse(&self, minimum_string_characters: Option<u32>) {
        self.harness
            .analysis(&human("cli", "alice"))
            .analyze_static(AnalyzeStaticRequest {
                input: self.input.clone(),
                minimum_string_characters,
                ..Default::default()
            })
            .await
            .unwrap();
    }

    pub(crate) fn queries(&self) -> QueryServiceClient<LocalTransport> {
        query_client(&self.harness)
    }

    /// Records `value` about the address `subject` as `who` and returns the claim identity.
    pub(crate) async fn decide_as(
        &self,
        who: &AttributionRecord,
        subject: StagedAddress,
        value: claim_value::Value,
    ) -> String {
        self.try_decide(who, subject, value).await.unwrap()
    }

    pub(crate) async fn decide(&self, subject: StagedAddress, value: claim_value::Value) -> String {
        self.decide_as(&human("cli", "alice"), subject, value).await
    }

    async fn try_decide(
        &self,
        who: &AttributionRecord,
        subject: StagedAddress,
        value: claim_value::Value,
    ) -> Result<String, ConnectError> {
        let receipt = self
            .harness
            .annotation(who)
            .decide_fact(DecideFactRequest {
                subject: SubjectRef {
                    subject: Some(subject_ref::Subject::from(ElementRef {
                        input: self.input.clone(),
                        stage: subject.stage,
                        address: subject.address,
                        ..Default::default()
                    })),
                    ..Default::default()
                }
                .into(),
                value: ClaimValue {
                    value: Some(value),
                    ..Default::default()
                }
                .into(),
                ..Default::default()
            })
            .await?
            .into_owned()
            .receipt;
        Ok(receipt.claim_id.clone())
    }
}

/// The form a query takes an address in.
pub(crate) fn queried(address: &StagedAddress) -> QueriedAddress {
    QueriedAddress {
        stage: address.stage,
        address: Some(address.address),
        ..Default::default()
    }
}

/// The query client of a harness, without a principal.
pub(crate) fn query_client(harness: &Harness) -> QueryServiceClient<LocalTransport> {
    QueryServiceClient::new(harness.transport.clone(), Harness::anonymous_config())
}

/// The runtime form of an address.
pub(crate) fn runtime(address: u64) -> StagedAddress {
    StagedAddress {
        stage: ImageStage::IMAGE_STAGE_RUNTIME_IMAGE.into(),
        address,
        ..Default::default()
    }
}

/// The file-stage form of a runtime address of the code section of a small image.
pub(crate) fn file(address: u64) -> StagedAddress {
    StagedAddress {
        stage: ImageStage::IMAGE_STAGE_FILE_IMAGE.into(),
        address: address - SMALL_IMAGE_TEXT_ADDRESS + SMALL_IMAGE_CODE_FILE_OFFSET as u64,
        ..Default::default()
    }
}

/// An address of the code section in `stage`.
pub(crate) fn staged(stage: ImageStage, address: u64) -> StagedAddress {
    match stage {
        ImageStage::IMAGE_STAGE_FILE_IMAGE => file(address),
        ImageStage::IMAGE_STAGE_RUNTIME_IMAGE | ImageStage::IMAGE_STAGE_UNSPECIFIED => {
            runtime(address)
        }
    }
}

pub(crate) fn cross_reference(
    kind: CrossReferenceKind,
    target: StagedAddress,
    membership: ReferenceMembership,
) -> claim_value::Value {
    claim_value::Value::from(ReferenceAssertion {
        kind: kind.into(),
        target: target.into(),
        membership: membership.into(),
        ..Default::default()
    })
}

fn targets(members: Vec<StagedAddress>, extent: SetExtent) -> TargetSetAssertion {
    TargetSetAssertion {
        members,
        extent: extent.into(),
        ..Default::default()
    }
}

pub(crate) fn call_targets(members: Vec<StagedAddress>, extent: SetExtent) -> claim_value::Value {
    claim_value::Value::CallTargets(Box::new(targets(members, extent)))
}

pub(crate) fn switch_targets(members: Vec<StagedAddress>, extent: SetExtent) -> claim_value::Value {
    claim_value::Value::SwitchTargets(Box::new(targets(members, extent)))
}

pub(crate) fn boundaries(start: StagedAddress, length: u64) -> claim_value::Value {
    claim_value::Value::from(FunctionBodyAssertion {
        ranges: vec![StagedRange {
            start: start.into(),
            length,
            ..Default::default()
        }],
        ..Default::default()
    })
}

pub(crate) fn no_return(behavior: ReturnBehavior) -> claim_value::Value {
    claim_value::Value::NoReturn(behavior.into())
}

/// The `ProtoJSON` form of a response.
pub(crate) fn json(response: &impl Serialize) -> serde_json::Value {
    serde_json::to_value(response).unwrap()
}

/// Whether `text` appears anywhere in `value`.
pub(crate) fn mentions(value: &serde_json::Value, text: &str) -> bool {
    value.to_string().contains(text)
}

/// The row of a reference answer whose source is `source` and whose destination is `destination`.
pub(crate) fn row(
    response: &serde_json::Value,
    source: u64,
    destination: Option<u64>,
) -> serde_json::Value {
    let address = |row: &serde_json::Value, side: &str| {
        row.get(side)
            .and_then(|found| found.get("address"))
            .and_then(serde_json::Value::as_str)
            .map(ToOwned::to_owned)
    };
    response["references"]
        .as_array()
        .and_then(|rows| {
            rows.iter().find(|row| {
                address(row, "source") == Some(source.to_string())
                    && address(row, "destination") == destination.map(|found| found.to_string())
            })
        })
        .cloned()
        .unwrap_or_else(|| panic!("no row {source} to {destination:?} in {response}"))
}
