mod gix_version_control;
mod install;
mod merge_driver_plan;
mod operation_state;
mod real_path;
mod redirection;
mod repository_setup;
mod trusted_open;

pub use gix_version_control::GixVersionControl;
pub(crate) use real_path::real_path;
pub(crate) use redirection::refuse_unallowed_redirection;
pub use repository_setup::RepositorySetup;
pub(crate) use trusted_open::{Owner, open as open_trusted, owned_by_this_account};
