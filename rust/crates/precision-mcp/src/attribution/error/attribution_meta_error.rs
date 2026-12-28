use precision_bounded_text::TextValueError;
use thiserror::Error;

/// Why the attribution a request states in its `_meta` is refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AttributionMetaError {
    /// The value of the attribution key is not an object.
    #[error("the `_meta` key {key} is not an object")]
    NotAnObject {
        /// The key.
        key: &'static str,
    },
    /// A member of the attribution object is not text.
    #[error("the member {member} of the attribution is not text")]
    NotText {
        /// The member.
        member: &'static str,
    },
    /// A member of the attribution object is refused.
    #[error("the member {member} of the attribution is refused")]
    Refused {
        /// The member.
        member: &'static str,
        /// Why.
        #[source]
        source: TextValueError,
    },
    /// The decision origin is neither `human` nor `llm`.
    #[error("the decision origin {value:?} is neither \"human\" nor \"llm\"")]
    UnknownOrigin {
        /// What the request stated.
        value: String,
    },
}
