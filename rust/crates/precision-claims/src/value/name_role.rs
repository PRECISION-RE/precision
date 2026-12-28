use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Part a name claim plays for its element.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(rename_all = "snake_case")]
#[wire(view = NameRoleView)]
#[wire_source(error = NameRoleSourceError, constructed, buffered_error = NameRoleBufferedSourceError)]
pub enum NameRole {
    /// The name competes to be the primary name of the element.
    Primary,
    /// A true name of the same body, such as one of several folded functions; it never competes.
    Alias,
}

impl NameRole {
    /// Snake-case name of the role, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Alias => "alias",
        }
    }
}
