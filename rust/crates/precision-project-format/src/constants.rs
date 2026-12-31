//! Constants of the project format: names of the tree, the shape of the entity paths and the version.

#[cfg(windows)]
use std::time::Duration;

/// Directory of the project tree, directly under the project root.
pub const PROJECT_DIRECTORY: &str = "precision";

/// Local project-state directory excluded from version control.
///
/// Stores the journal, in-flight pass record and input locations.
/// Version-control connectors receive this directory from their caller.
pub const LOCAL_STATE_DIRECTORY: &str = ".precision";

/// Name of the manifest file, in [`PROJECT_DIRECTORY`].
pub const MANIFEST_FILE_NAME: &str = "project.json";

/// Directory of the entity files, in [`PROJECT_DIRECTORY`].
pub const ENTITIES_DIRECTORY: &str = "entities";

/// Directory of durable conflict review files.
pub const CONFLICTS_DIRECTORY: &str = "conflicts";

/// Namespace of immutable merge reviews within the conflict directory.
pub const MERGE_REVIEWS_DIRECTORY: &str = "merge";

/// Directory of address-independent semantic type entity files.
pub const TYPES_DIRECTORY: &str = "types";

/// Directory of content-addressed evidence files, in [`PROJECT_DIRECTORY`].
pub const EVIDENCE_DIRECTORY: &str = "evidence";

/// Leading address characters spelling each shard directory of an evidence file.
pub(crate) const EVIDENCE_SHARD_CHARS: usize = 2;

/// Address file depth below its entity directory: input, stage, shard, file.
pub(crate) const ADDRESS_ENTITY_TREE_DEPTH: usize = 4;

/// Semantic type file depth below its entity directory.
pub(crate) const TYPE_ENTITY_TREE_DEPTH: usize = 1;

/// Conflict review file depth below its record directory.
pub(crate) const CONFLICT_TREE_DEPTH: usize = 1;

/// Review file depth below the merge-review namespace directory.
pub(crate) const MERGE_REVIEW_TREE_DEPTH: usize = 1;

/// Depth of the evidence tree: two shard directories, then the evidence files.
pub(crate) const EVIDENCE_TREE_DEPTH: usize = 3;

/// Extension of canonical record files: JSON Lines.
pub const JSON_LINES_FILE_EXTENSION: &str = "jsonl";

/// Separator of the components of a project-relative path, whatever the operating system.
pub const PATH_SEPARATOR: char = '/';

/// Project directory and record-domain directory in a canonical path prefix.
pub(crate) const RECORD_DOMAIN_PREFIX_COMPONENTS: usize = 2;

/// Directory of the entities of the file image stage.
pub const FILE_IMAGE_DIRECTORY: &str = "file_image";

/// Directory of the entities of the runtime image stage.
pub const RUNTIME_IMAGE_DIRECTORY: &str = "runtime_image";

/// Bits of an address spelled by the name of an entity file; the bits above name its shard directory.
pub const ENTITY_FILE_ADDRESS_BITS: u32 = 16;

/// Hexadecimal digits spelling the bits of an address named by an entity file.
pub const ENTITY_FILE_HEX_DIGITS: usize = 4;

/// Hexadecimal digits spelling the bits of an address named by a shard directory.
pub const ENTITY_SHARD_HEX_DIGITS: usize = 12;

/// Prefix of the name of a file written before it replaces its target.
pub const TEMPORARY_FILE_PREFIX: &str = ".precision-";

/// Suffix of the name of a file written before it replaces its target.
pub const TEMPORARY_FILE_SUFFIX: &str = ".tmp";

/// Line terminator of every record.
pub const LINE_FEED: u8 = b'\n';

/// Major number of the project format version.
pub const FORMAT_VERSION_MAJOR: u64 = 0;

/// Minor number of the project format version.
pub const FORMAT_VERSION_MINOR: u64 = 0;

/// Patch number of the project format version.
pub const FORMAT_VERSION_PATCH: u64 = 5;

/// Domain separation of canonical conflict review evidence digests, version 2: examined namespaces enter by their
/// semantic key and evidence term.
pub(crate) const CONFLICT_REVIEW_REVISION_DOMAIN: &[u8] =
    b"precision/conflict-review-revision/v2\0";

/// Domain separation of the evidence term of a legacy inline examined namespace.
pub(crate) const LEGACY_EXAMINED_TERM_DOMAIN: &[u8] = b"precision/legacy-examined-namespace/v1\0";

/// Domain separation of side-free merge evidence identities.
pub(crate) const MERGE_RECORD_ID_DOMAIN: &[u8] = b"precision/merge-record/v1\0";

/// Distinct alternatives required for a contested manifest member.
pub(crate) const MIN_CONTESTED_ALTERNATIVES: usize = 2;

/// Minimum actual parent count of a historical merge commit.
pub(crate) const MIN_EVALUATED_MERGE_PARENTS: usize = 2;

/// Records held by one evidence chunk file; a fixed layout constant, never configuration.
pub const EVIDENCE_RECORDS_PER_CHUNK: usize = 64;

/// Domain separation of the stored-byte address of an evidence file.
pub(crate) const EVIDENCE_ADDRESS_DOMAIN: &[u8] = b"precision/evidence-file-address/v1\0";

/// First wait before a change of a file is tried again while another program holds it.
#[cfg(windows)]
pub(crate) const HELD_FILE_FIRST_WAIT: Duration = Duration::from_millis(1);

/// Longest wait between two attempts to change a held file; each wait doubles the previous one up to this one.
#[cfg(windows)]
pub(crate) const HELD_FILE_LONGEST_WAIT: Duration = Duration::from_millis(100);

/// Time one command may wait for the programs that hold its files, all its files together.
#[cfg(windows)]
pub(crate) const HELD_FILE_WAIT_LIMIT: Duration = Duration::from_secs(2);

/// Win32 error of an operation the system denies, a rename onto a held file among them.
#[cfg(windows)]
pub(crate) const ERROR_ACCESS_DENIED: i32 = 5;

/// Win32 error of an operation that another handle on the file does not share.
#[cfg(windows)]
pub(crate) const ERROR_SHARING_VIOLATION: i32 = 32;

/// Win32 error of a read of bytes that another handle has locked.
#[cfg(windows)]
pub(crate) const ERROR_LOCK_VIOLATION: i32 = 33;

/// Win32 sharing mode that lets other handles read a file.
#[cfg(windows)]
pub(crate) const FILE_SHARE_READ: u32 = 0x0000_0001;

/// Win32 sharing mode that lets other handles delete or rename a file.
#[cfg(windows)]
pub(crate) const FILE_SHARE_DELETE: u32 = 0x0000_0004;

/// The times an extended attribute that grows between its size and its reading is asked.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
pub(crate) const ATTRIBUTE_READ_ATTEMPTS: u32 = 3;

/// Win32 right to read a file, its access rights included.
#[cfg(windows)]
pub(crate) const GENERIC_READ_ACCESS: u32 = 0x8000_0000;

/// Win32 right to write a file.
#[cfg(windows)]
pub(crate) const GENERIC_WRITE_ACCESS: u32 = 0x4000_0000;

/// The times a replacement that stops half-way is made before what it carries is given up.
#[cfg(windows)]
pub(crate) const REPLACEMENT_ATTEMPTS: u32 = 3;

/// Win32 right to change the access rights of a file.
#[cfg(windows)]
pub(crate) const WRITE_DAC_ACCESS: u32 = 0x0004_0000;

/// How the system writes the start of a list of access rights that inherits none from its folder.
#[cfg(windows)]
pub(crate) const PROTECTED_DACL_PREFIX: &str = "D:P";

/// Win32 error of an operation that the file system does not implement.
#[cfg(windows)]
pub(crate) const ERROR_INVALID_FUNCTION: i32 = 1;

/// Win32 error of a request that is not supported.
#[cfg(windows)]
pub(crate) const ERROR_NOT_SUPPORTED: i32 = 50;

/// Win32 error of a replacement that could not remove the replaced file, which stays as it was.
#[cfg(windows)]
pub(crate) const ERROR_UNABLE_TO_REMOVE_REPLACED: i32 = 1175;

/// Win32 error of a replacement that could not rename the new file, with both files under their names.
#[cfg(windows)]
pub(crate) const ERROR_UNABLE_TO_MOVE_REPLACEMENT: i32 = 1176;

/// Win32 error of a replacement that moved the replaced file aside and could not rename the new one.
#[cfg(windows)]
pub(crate) const ERROR_UNABLE_TO_MOVE_REPLACEMENT_2: i32 = 1177;

/// Suffix of the name under which a change sets aside the file it takes the place of, until it is judged.
pub(crate) const ASIDE_SUFFIX: &str = ".precision-aside";

/// The staged file before an exclusive move to the vacant name. Its absence cannot prove a gap.
pub(crate) const PROPOSAL_SUFFIX: &str = ".precision-proposed";

/// A file displaced by a replacement, including an atomic exchange.
pub(crate) const EXCHANGED_SUFFIX: &str = ".precision-exchanged";

/// File inside a spare directory when exclusive rename is unavailable.
pub(crate) const DISPLACED_FILE_NAME: &str = "working";

/// Private link used to check whether a displaced file could be restored.
pub(crate) const DISPLACED_LINK_PROBE: &str = "link-probe";

/// Only the owner may access names in a reserved directory.
#[cfg(unix)]
pub(crate) const RESERVATION_MODE: u32 = 0o700;

/// Suffix of the name under which the content of the product is set aside while a version goes back.
pub(crate) const ASIDE_BACK_SUFFIX: &str = ".precision-aside-back";

/// Suffix of the name under which a version of another program stays when its own name holds yet another.
pub(crate) const KEPT_SUFFIX: &str = ".precision-kept";

/// Attempts of a change on a system without holders, whose name another program changes meanwhile.
#[cfg(not(windows))]
pub(crate) const LOOK_AGAIN_ATTEMPTS: u32 = 8;

/// Win32 access right to delete or rename a file.
#[cfg(windows)]
pub(crate) const DELETE_ACCESS: u32 = 0x0001_0000;

/// Win32 open flag that admits a directory.
#[cfg(windows)]
pub(crate) const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

/// Win32 open flag that opens a reparse point itself, never its target.
#[cfg(windows)]
pub(crate) const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// Permission bits of the temporary sibling of a replacement, open to its writer alone.
#[cfg(unix)]
pub(crate) const STAGED_FILE_MODE: u32 = 0o600;
