//! Constants of the git connector: the files it manages and the points where a checkpoint can be cut.

/// Directory of the project tree, at the root of the repository.
pub const PROJECT_DIRECTORY: &str = "precision";

/// Entry of the working tree directory that makes it a repository.
pub const REPOSITORY_ENTRY: &str = ".git";

/// File listing what git ignores.
pub const IGNORE_FILE: &str = ".gitignore";

/// File carrying the attributes of the project tree.
pub const ATTRIBUTES_FILE: &str = ".gitattributes";

/// Suffix of the directory name in the line of the ignore file that keeps the local state out of the repository.
pub const IGNORE_DIRECTORY_SUFFIX: &str = "/";

/// Line of the attributes file that selects the semantic merge driver and line feeds for the project tree.
pub const ATTRIBUTES_LINE: &str = "precision/** merge=precision text eol=lf";

/// Name of the merge driver in the repository configuration.
pub const MERGE_DRIVER_NAME: &str = "precision";

/// Description of the merge driver in the repository configuration.
pub const MERGE_DRIVER_DESCRIPTION: &str = "Precision semantic merge of claim files";

/// Placeholders git replaces in the driver command: base, ours, theirs and the path of the file.
pub const MERGE_DRIVER_ARGUMENTS: &str = "%O %A %B %P";

/// Prefix of the name of a file a crash left behind while it was replaced.
pub const TEMPORARY_FILE_PREFIX: &str = ".precision-";

/// Suffix of the name of a file a crash left behind while it was replaced.
pub const TEMPORARY_FILE_SUFFIX: &str = ".tmp";

/// Identity a commit is made under when neither the request nor the repository configuration names one.
pub const FALLBACK_IDENTITY_NAME: &str = "Precision";

/// Hook that can refuse a commit before it is made.
pub const PRE_COMMIT_HOOK: &str = "pre-commit";

/// Hook that can refuse or reword the message of a commit.
pub const COMMIT_MESSAGE_HOOK: &str = "commit-msg";

/// Hook run after a commit is made.
pub const POST_COMMIT_HOOK: &str = "post-commit";

/// Name of the file holding the message handed to the commit-message hook.
pub const COMMIT_MESSAGE_FILE: &str = "COMMIT_EDITMSG";

/// Cut point: the objects of a checkpoint are written and flushed, and no reference has moved.
#[cfg(feature = "fault-injection")]
pub const CHECKPOINT_OBJECTS_WRITTEN: precision_cut_points::CutPoint =
    precision_cut_points::CutPoint::new("checkpoint-objects-written");

/// Cut point: the branch points at the new commit and the reference is not flushed yet.
#[cfg(feature = "fault-injection")]
pub const CHECKPOINT_REF_MOVED_BEFORE_FLUSH: precision_cut_points::CutPoint =
    precision_cut_points::CutPoint::new("checkpoint-ref-moved-before-flush");

/// Characters no component of a path of the project tree may hold: the Windows separator and the string terminator.
pub const BANNED_PATH_CHARACTERS: [char; 2] = ['\\', '\0'];
