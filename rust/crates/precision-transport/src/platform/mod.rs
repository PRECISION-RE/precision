//! What differs between the operating systems: the account, the name of the endpoint and the access control of the
//! listener.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub(crate) use unix::{
    current_account, dial, listener_options, local_name, prepare_directory, private_base,
    verify_directory,
};
#[cfg(windows)]
pub(crate) use windows::{
    current_account, dial, guard_directory, listener_options, local_name, prepare_directory,
    private_base, record_staging_directory, restrict_record, verify_record,
};
