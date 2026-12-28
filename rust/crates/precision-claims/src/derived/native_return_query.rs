use super::ReadSelector;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Actual native return-property read and its consulted continuation decision.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    bon::Builder,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = NativeReturnQueryView)]
#[wire_source(error = NativeReturnQuerySourceError, constructed, buffered_error = NativeReturnQueryBufferedSourceError)]
pub struct NativeReturnQuery {
    pub(crate) selector: ReadSelector,
    pub(crate) suppressed: bool,
}

impl NativeReturnQuery {
    /// Complete mapped or explicitly unmapped return-property selector.
    #[must_use]
    pub const fn selector(&self) -> &ReadSelector {
        &self.selector
    }

    /// Whether the consulted declaration suppressed this call's continuation.
    #[must_use]
    pub const fn suppressed(&self) -> bool {
        self.suppressed
    }
}
