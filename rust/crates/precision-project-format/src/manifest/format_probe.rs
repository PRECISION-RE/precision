use serde::Deserialize;

use crate::version::FormatVersion;

/// The one member of a manifest that every release reads, whatever else the manifest holds.
#[derive(Deserialize)]
pub(super) struct FormatProbe {
    pub(super) format: FormatVersion,
}
