/// Windows file sharing permits readers while refusing replacement and deletion.
#[cfg(windows)]
pub(super) const FILE_SHARE_READ: u32 = 1;
