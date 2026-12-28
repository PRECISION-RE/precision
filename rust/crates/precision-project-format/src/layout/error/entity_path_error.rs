use precision_types::TypeIdParseError;
use thiserror::Error;

/// Rejection of a path that does not name an entity file.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EntityPathError {
    /// A semantic type file lacks the canonical entity extension.
    #[error("{component:?} lacks the semantic type entity extension")]
    TypeFileExtension {
        /// File name read.
        component: String,
    },
    /// A semantic type file carries a malformed identity.
    #[error("{component:?} carries an invalid semantic type identity: {source}")]
    TypeIdentity {
        /// File name read.
        component: String,
        /// Typed identity rejection.
        #[source]
        source: TypeIdParseError,
    },
    /// The path is not `precision/entities/<input>/<stage>/<shard>/<file>` in its components.
    #[error("{path:?} is not an entity file path")]
    NotAnEntityPath {
        /// The path read.
        path: String,
    },
    /// The directory below the entities directory is not the lowercase hexadecimal spelling of an input identity.
    #[error("{component:?} is not an input identity")]
    MalformedInput {
        /// The directory name read.
        component: String,
    },
    /// The directory below the input directory names no image stage.
    #[error("{stage:?} names no image stage")]
    UnknownStage {
        /// The directory name read.
        stage: String,
    },
    /// The shard directory is not the lowercase hexadecimal spelling of the high bits of an address.
    #[error("{component:?} is not a shard directory name")]
    MalformedShard {
        /// The directory name read.
        component: String,
    },
    /// The file name is not the lowercase hexadecimal spelling of the low bits of an address with the entity extension.
    #[error("{component:?} is not an entity file name")]
    MalformedFileName {
        /// The file name read.
        component: String,
    },
}
