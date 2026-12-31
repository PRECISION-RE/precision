//! Values of the identity a build takes from its own executable.

/// Bytes of the executable that one read hands to the digest.
pub(super) const DIGEST_BLOCK_BYTES: usize = 64 * 1024;

/// Link of the system to the executable of the process that opens it.
#[cfg(target_os = "linux")]
pub(super) const SELF_EXECUTABLE: &str = "/proc/self/exe";

/// Files mapped into the memory of the process that reads it.
#[cfg(target_os = "linux")]
pub(super) const SELF_MAPPINGS: &str = "/proc/self/maps";

/// Fields of a line of the memory map that come before the path of the mapped file.
#[cfg(target_os = "linux")]
pub(super) const MAPPING_FIELDS_BEFORE_PATH: usize = 5;

/// Windows code of a file that another program holds without sharing it.
#[cfg(windows)]
pub(super) const ERROR_SHARING_VIOLATION: i32 = 32;

/// Windows code of bytes that another program locked.
#[cfg(windows)]
pub(super) const ERROR_LOCK_VIOLATION: i32 = 33;
