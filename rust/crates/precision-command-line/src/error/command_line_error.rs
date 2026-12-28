use thiserror::Error;

/// Why an invocation could not be turned into a request.
#[derive(Debug, Error)]
pub enum CommandLineError {
    /// The operation is not one of the registry.
    #[error("there is no command {name:?}")]
    UnknownCommand {
        /// The name asked for.
        name: String,
    },
    /// A value cannot be read as the kind its argument takes.
    #[error("the value {value:?} of --{argument} is not {expected}")]
    InvalidValue {
        /// The argument.
        argument: String,
        /// The value.
        value: String,
        /// What the argument takes.
        expected: &'static str,
    },
    /// The operation is not a method the command line can call.
    #[error("the operation {operation:?} is not of the form package.Service.Method")]
    MalformedOperation {
        /// The name of the operation.
        operation: String,
    },
    /// The answer of the daemon is not JSON.
    #[error("the answer is not JSON")]
    MalformedAnswer(#[source] serde_json::Error),
    /// The answer, rewritten for the command line, cannot be written back as JSON.
    #[error("the answer cannot be written as JSON")]
    AnswerNotWritable(#[source] serde_json::Error),
}
