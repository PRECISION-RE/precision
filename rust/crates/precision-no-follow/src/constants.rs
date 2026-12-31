//! Attributes and codes of Windows the look depends on.

/// A handle that lets others read what it holds.
pub(crate) const FILE_SHARE_READ: u32 = 0x0000_0001;

/// A handle that lets others write in what it holds.
pub(crate) const FILE_SHARE_WRITE: u32 = 0x0000_0002;

/// A handle that lets others rename or remove what it holds.
pub(crate) const FILE_SHARE_DELETE: u32 = 0x0000_0004;

/// Access to the attributes of a file alone.
pub(crate) const FILE_READ_ATTRIBUTES: u32 = 0x0000_0080;

/// Opens a folder as a file is opened.
pub(crate) const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

/// Opens a link or another reparse point itself, not what it leads to.
pub(crate) const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// The entry is a reparse point: a link, or a placeholder that a provider fills.
pub(crate) const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

/// The system refuses the access that was asked for.
pub(crate) const ERROR_ACCESS_DENIED: i32 = 5;

/// Another handle does not share the access that was asked for.
pub(crate) const ERROR_SHARING_VIOLATION: i32 = 32;
