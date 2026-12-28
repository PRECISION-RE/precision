use precision_contract::precision::analysis::v1 as wire;
use precision_journal::NamespaceSource;

/// Shared request role and truthful production availability projection.
pub(crate) struct NativeSourceMapping;

impl NativeSourceMapping {
    pub(crate) fn parse(
        value: buffa::EnumValue<wire::NativeNamespaceSource>,
    ) -> Result<NamespaceSource, connectrpc::ConnectError> {
        match value.as_known() {
            Some(
                wire::NativeNamespaceSource::Unspecified | wire::NativeNamespaceSource::Observed,
            ) => Ok(NamespaceSource::Observed),
            Some(wire::NativeNamespaceSource::Confirmed) => Ok(NamespaceSource::Confirmed),
            None => Err(connectrpc::ConnectError::new(
                connectrpc::ErrorCode::InvalidArgument,
                "the namespace source is not defined",
            )),
        }
    }

    pub(crate) const fn project(source: NamespaceSource) -> wire::NativeNamespaceSource {
        match source {
            NamespaceSource::Observed => wire::NativeNamespaceSource::Observed,
            NamespaceSource::Confirmed => wire::NativeNamespaceSource::Confirmed,
        }
    }

    pub(crate) const fn availability(available: bool) -> wire::NativeSourceAvailability {
        if available {
            wire::NativeSourceAvailability::Available
        } else {
            wire::NativeSourceAvailability::Unavailable
        }
    }
}
