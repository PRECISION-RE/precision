use connectrpc::ConnectError;
use precision_binary_model::InputIdentity;
use precision_journal::CacheWriteOutcome;
use precision_operations::OperationError;
use precision_operations::{ProviderRole, StaticCacheOutcome};
use precision_reproducibility::UncachedReason;
use precision_resource_bounds::ResourceBoundError;
use std::error::Error;

mod response_capacity;

pub(super) use response_capacity::encoded_terminal_maximum;

pub(super) fn result_revisions() -> (
    precision_journal::AnalysisRevision,
    precision_journal::AnalysisRevision,
) {
    use precision_journal::{AnalysisRevision, Sequence};
    let read_revision = AnalysisRevision::builder()
        .canonical(Sequence::new(7))
        .derived(Sequence::new(u64::MAX))
        .incarnation(InputIdentity::of_content(b"result-read-store"))
        .view(InputIdentity::of_content(b"result-read-view"))
        .build();
    let published_revision = AnalysisRevision::builder()
        .canonical(Sequence::new(u64::MAX))
        .derived(Sequence::new(11))
        .incarnation(InputIdentity::of_content(b"result-published-store"))
        .view(InputIdentity::of_content(b"result-published-view"))
        .build();
    (read_revision, published_revision)
}

pub(super) fn cache_outcomes() -> Vec<StaticCacheOutcome> {
    let witness = InputIdentity::of_content(b"scoped-cache-witness");
    let current = InputIdentity::of_content(b"scoped-cache-current");
    let mut outcomes = vec![StaticCacheOutcome::Hit { witness }];
    for outcome in [
        CacheWriteOutcome::Stored,
        CacheWriteOutcome::Unchanged,
        CacheWriteOutcome::StaleIncarnation { current },
        CacheWriteOutcome::CandidateViewChanged {
            current: result_revisions().1,
        },
    ] {
        outcomes.push(StaticCacheOutcome::Published { witness, outcome });
    }
    for provider in [
        ProviderRole::LoadOrigin,
        ProviderRole::PrimaryDecoder,
        ProviderRole::Metadata,
        ProviderRole::NativeAnalysis,
    ] {
        for cause in [
            UncachedReason::UnknownProvider,
            UncachedReason::MutableConfiguration,
            UncachedReason::MissingArtifact,
            UncachedReason::UnidentifiedExternalInput,
        ] {
            outcomes.push(StaticCacheOutcome::Uncached { provider, cause });
        }
    }
    outcomes
}

pub(super) fn bound(error: &ConnectError) -> &ResourceBoundError {
    let mut current: &(dyn Error + 'static) = error;
    loop {
        if let Some(bound) = current.downcast_ref::<ResourceBoundError>() {
            return bound;
        }
        current = current
            .source()
            .expect("projection refusal retains its original bound");
    }
}

pub(super) fn long_public_refusal() -> OperationError {
    OperationError::InputUnreadable {
        path: std::path::PathBuf::from("public-input".repeat(1024)),
        source: std::io::Error::new(std::io::ErrorKind::NotFound, "complete source detail"),
    }
}

pub(super) fn initiating_attribution() -> precision_attribution::TrackedAttribution {
    precision_attribution::TrackedAttribution::Minimal(
        precision_attribution::MinimalAttribution::new(
            precision_attribution::ClientName::new("client-é\"\\".to_owned()).unwrap(),
        ),
    )
}

pub(super) fn initiating_response()
-> precision_contract::precision::analysis::v1::RecomputeSelectedAnalysisResponse {
    let caller = initiating_attribution();
    precision_contract::precision::analysis::v1::RecomputeSelectedAnalysisResponse {
        initiated_by:
            crate::mapping::tracked_attribution_mapping::TrackedAttributionMapping::attribution(
                &caller,
            )
            .into(),
        ..Default::default()
    }
}
