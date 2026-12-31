/// Legacy Windows path budget, including the terminating null.
#[cfg(windows)]
pub(super) const LEGACY_WINDOWS_PATH_UNITS: usize = 260;

/// Target below the legacy budget whose temporary sibling exceeds it.
#[cfg(windows)]
pub(super) const NEAR_LIMIT_TARGET_UNITS: usize = 256;

/// Target exceeding the legacy Windows path budget.
#[cfg(windows)]
pub(super) const LONG_TARGET_UNITS: usize = 300;

/// Maximum fixture directory-component length.
#[cfg(windows)]
pub(super) const DIRECTORY_COMPONENT_UNITS: usize = 32;

/// The names one file of an NTFS volume takes at most.
///
/// See <https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-createhardlinkw>.
#[cfg(windows)]
pub(super) const NAMES_OF_A_FILE: u32 = 1024;

/// Entity leaf used by the materialization fixture.
pub(super) const ENTITY_FILE_NAME: &str = "1000.jsonl";

/// Persisted bytes before replacement.
pub(super) const ORIGINAL_BYTES: &[u8] = b"original materialized content";

/// Complete bytes published by replacement.
pub(super) const REPLACEMENT_BYTES: &[u8] = b"replacement materialized content";

/// Windows temporary-file attribute bit.
///
/// See <https://learn.microsoft.com/en-us/windows/win32/fileio/file-attribute-constants>.
#[cfg(windows)]
pub(super) const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;

/// Read access of a handle.
#[cfg(windows)]
pub(super) const GENERIC_READ: u32 = 0x8000_0000;

/// Access to the attributes of a file only, as a metadata indexer opens it.
#[cfg(windows)]
pub(super) const FILE_READ_ATTRIBUTES: u32 = 0x0080;

/// Sharing of a handle that lets others read, write and delete, as a scanning filter opens a file.
#[cfg(windows)]
pub(super) const SHARE_READ_WRITE_DELETE: u32 = 0x0007;

/// Sharing of a handle that lets others read and write, the default of the C runtime.
#[cfg(windows)]
pub(super) const SHARE_READ_WRITE: u32 = 0x0003;

/// Sharing of a handle that lets others read only.
#[cfg(windows)]
pub(super) const SHARE_READ: u32 = 0x0001;

/// Sharing of a handle that lets no other handle read, write or delete.
#[cfg(windows)]
pub(super) const SHARE_NOTHING: u32 = 0x0000;

/// Windows attribute of a file the shell does not list.
///
/// See <https://learn.microsoft.com/en-us/windows/win32/fileio/file-attribute-constants>.
#[cfg(windows)]
pub(super) const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;

/// Name of a stream beside the content of an NTFS file.
#[cfg(windows)]
pub(super) const NAMED_STREAM_SUFFIX: &str = ":precision-note";

/// Name of an extended attribute a program other than the product sets.
#[cfg(unix)]
pub(super) const XATTR_NAME: &str = "user.precision-note";

/// Mode a program other than the product gave a file.
#[cfg(unix)]
pub(super) const KEPT_MODE: u32 = 0o640;

/// Value of the stream or of the extended attribute.
pub(super) const STREAM_BYTES: &[u8] = b"written beside the content";

/// The group every account belongs to, as `icacls` names it in any language of the system.
#[cfg(windows)]
pub(super) const EVERY_ACCOUNT: &str = "*S-1-1-0";

/// Time a holder of the tests keeps its handle before it lets go.
#[cfg(windows)]
pub(super) const HOLD_INSTANT: std::time::Duration = std::time::Duration::from_millis(100);
