//! Windows endpoint names, identities and file security.

mod dial;
mod directory_security;
mod endpoint;
mod user_only_descriptor;

pub(crate) use dial::dial;
pub(crate) use directory_security::{
    guard_directory, prepare_directory, private_base, record_staging_directory, restrict_record,
    verify_record,
};
pub(crate) use endpoint::{current_account, listener_options, local_name};
