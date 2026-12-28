use precision_claims::ProducerVersion;
use precision_project_format::{EntityFile, HistoricalMergeError, HistoricalProjectEvaluation};
use precision_resource_bounds::ResourceBounds;
use precision_version_control::RevisionId;

use crate::common::{element, numbered_claim};
use crate::history_fixture::GraphRepository;

pub(super) const PRODUCT_VERSION: &str = "0.0.21";

pub(super) use crate::history_fixture::project_commit;

pub(super) fn evaluate(
    repository: &GraphRepository,
    revision: &RevisionId,
    bounds: &ResourceBounds,
) -> Result<HistoricalProjectEvaluation, HistoricalMergeError> {
    HistoricalProjectEvaluation::evaluate(
        &repository.connector,
        revision,
        &ProducerVersion::new(PRODUCT_VERSION).unwrap(),
        bounds,
    )
}

pub(super) fn retracted() -> Vec<u8> {
    EntityFile::builder()
        .element(element(0x1000))
        .claims([numbered_claim(0x1000, 0).retracted()])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap()
}
