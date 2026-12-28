//! The endpoint on Windows: a named pipe whose security descriptor admits the account of the daemon and nobody else.

use std::io;
use std::path::Path;

use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Name, ToNsName};
use interprocess::os::windows::local_socket::ListenerOptionsExt;
use interprocess::os::windows::security_descriptor::SecurityDescriptor;
use win_security_identifier::{GetCurrentSid, SecurityIdentifier};

use super::user_only_descriptor::UserOnlyDescriptor;
use crate::endpoint::{AccountId, EndpointName};
use crate::error::TransportError;

/// The user of the token of the process.
pub(crate) fn current_account() -> Result<AccountId, TransportError> {
    let sid = SecurityIdentifier::get_current_user_sid().map_err(TransportError::AccountRead)?;
    let text = sid.to_string();
    UserOnlyDescriptor::validate_account(&text)
        .map_err(TransportError::SecurityIdentifierRefused)?;
    AccountId::parse(&text).map_err(TransportError::AccountRefused)
}

/// The name of the pipe of `name`; the directory plays no part in a pipe name.
pub(crate) fn local_name(_directory: &Path, name: &EndpointName) -> io::Result<Name<'static>> {
    Ok(name
        .as_str()
        .to_ns_name::<GenericNamespaced>()?
        .into_owned())
}

/// The options of a listener whose pipe admits `account` and nobody else.
pub(crate) fn listener_options(
    name: Name<'static>,
    account: &AccountId,
) -> Result<ListenerOptions<'static>, TransportError> {
    let sddl = UserOnlyDescriptor::sddl(account.as_str())
        .map_err(TransportError::SecurityIdentifierRefused)?;
    let wide = widestring::U16CString::from_str(&sddl).map_err(TransportError::DescriptorText)?;
    let descriptor =
        SecurityDescriptor::deserialize(&wide).map_err(TransportError::DescriptorRejected)?;
    Ok(ListenerOptions::new()
        .name(name)
        .security_descriptor(descriptor))
}
