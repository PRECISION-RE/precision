//! The identity of the executing build and the providers it attests.

mod compiled_identity;
mod constants;
mod diagnostic;
mod error;
#[cfg(target_os = "linux")]
mod loaded_program;
mod opened_executable;
mod providers;
mod running_executable;

pub(crate) use diagnostic::{definition, write_identity};
pub(crate) use providers::analysis_parts;
pub(crate) use running_executable::open_running_executable;
