use thiserror::Error;

use crate::descriptor::DescriptorError;
use crate::json_schema::SchemaError;

/// Why the command line model could not be built.
#[derive(Debug, Error)]
pub enum CliModelError {
    /// A method carries no registry options, so it has no command name.
    #[error("the method {method} carries no registry options")]
    MethodWithoutOptions {
        /// Full name of the method.
        method: String,
    },
    /// The request message of a method is not in the set.
    #[error("the request message {message} of the method {method} is not in the descriptor set")]
    RequestNotFound {
        /// Full name of the method.
        method: String,
        /// Full name of the request message.
        message: String,
    },
    /// The options of an element could not be read.
    #[error("{0}")]
    Descriptor(#[from] DescriptorError),
    /// The schema of a request or a response could not be built.
    #[error("{0}")]
    Schema(#[from] SchemaError),
}
