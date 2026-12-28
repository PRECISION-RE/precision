use cargo_metadata::{Artifact, Metadata};
use precision_binary_model::InputIdentity;
use precision_build_provenance::BuildIdentity;
use serde::Serialize;

use super::{FeatureName, ProfileName};

#[derive(Debug, bon::Builder, Serialize)]
pub(super) struct PackageManifest<'a> {
    identity: &'a BuildIdentity,
    executable: &'a std::path::Path,
    final_sha256: InputIdentity,
    requested_profile: &'a ProfileName,
    requested_features: &'a [FeatureName],
    default_features: bool,
    compiler_artifact: &'a Artifact,
    workspace_resolution: &'a Metadata,
    lockfile_sha256: InputIdentity,
    finalization: Finalization,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub(super) enum Finalization {
    CopyWithPermissions,
}
