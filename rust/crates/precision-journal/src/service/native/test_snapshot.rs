use crate::{ArbitrationSnapshot, DerivedCatalog, Sequence};
use precision_binary_model::InputIdentity;
use precision_project_format::ProjectManifest;
use std::collections::BTreeMap;

pub(super) fn snapshot_for_generation(sequence: Sequence) -> ArbitrationSnapshot {
    ArbitrationSnapshot::builder()
        .manifest(ProjectManifest::builder().build())
        .entities(Vec::new())
        .clock(std::sync::Arc::new(precision_clock::SystemClock))
        .sequence(sequence)
        .catalog(
            DerivedCatalog::builder()
                .incarnation(InputIdentity::of_content(b"cache unit fixture store"))
                .revision(Sequence::NONE)
                .namespaces(BTreeMap::new())
                .build(),
        )
        .build()
        .unwrap()
}
