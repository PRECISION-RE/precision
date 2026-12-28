mod hosted_input;
mod hosted_load_error;
mod load_pass;

pub use hosted_input::HostedInput;
pub use hosted_load_error::HostedLoadError;

/// Name of the hosted pass that loads an input.
pub const LOAD_PASS_NAME: &str = "load-input";
