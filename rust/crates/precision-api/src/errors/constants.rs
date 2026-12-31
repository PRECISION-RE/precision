/// Public response to an internal server failure.
pub(super) const INTERNAL_ERROR_MESSAGE: &str = "internal server error";

/// Full protobuf name of the refusal message a refused store request carries as its error detail.
pub(crate) const STORE_LAYOUT_DETAIL_TYPE: &str = "precision.store.v1.StoreLayoutRefusal";

/// Full protobuf name of the message that carries the remedy of a refusal as its error detail.
pub(crate) const REMEDY_DETAIL_TYPE: &str = "precision.operation.v1.RefusalRemedy";

/// What a caller does with a page token that no longer continues its listing.
pub(crate) const PAGE_TOKEN_REMEDY: &str = "read the first page again";

/// The diagnostic carries both exact identities. Only the local writer can remove the failed row.
pub(super) const REPORT_DAMAGED_REMEDY: &str = "close the project daemon and run precision --mode direct \
discard-report --publication <report> --content <content> with the two identities above, then run \
analyze-static --view summary with the same input, entry points, minimum string length and resource settings";

/// What a caller does when no stored report answers its query.
pub(super) const REPORT_MISSING_REMEDY: &str = "run analyze-static with the summary view and the same input, \
entry points, minimum string length and resource settings, then ask again";

/// What a person does with a link where a file of the project belongs.
pub(super) const LINKED_REMEDY: &str =
    "Delete the link itself, not what it leads to, then give the command again.";

/// What a person does with a local state that came with the repository.
/// The steps name paths, so the command line writes them where the project is.
pub(super) const TRACKED_STATE_REMEDY: &str = "A person ends this: close the session that holds the project, \
run precision status on it in a terminal and follow the steps it prints.";

/// What a person does with a repository entry that leads nowhere.
pub(super) const BROKEN_ENTRY_REMEDY: &str = "A person ends this: restore the repository the entry names, or set \
aside the local state folder, whose tracking nothing shows any more, then the entry, and run precision init on the \
project.";

/// What a person does with a repository above the project that cannot be judged.
pub(super) const ENCLOSING_REPOSITORY_REMEDY: &str = "A person ends this: move the project out of the repository \
the message names, or make that repository readable.";

/// What a person does with the repository of another account.
pub(super) const FOREIGN_REPOSITORY_REMEDY: &str = "A person who trusts what is in it names the directory in \
safe.directory of the global git configuration.";

/// Where a caller looks when no function holds its address.
pub(super) const NO_FUNCTION_REMEDY: &str = "disassemble-range shows the bytes at an address";

/// What a caller does with the entry of another.
pub(super) const ENTRY_NOT_OWNED_REMEDY: &str = "Ask a human to undo or redo it.";

/// What a caller does when another reversed its entry last.
pub(super) const REVERT_NOT_OWNED_REMEDY: &str = "Keep what was decided, or ask a human to undo or redo the edit \
by its own entry, not by the entry of its undo or redo.";

/// What a caller does when only the changes of others could be reversed.
pub(super) const NOTHING_OWNED_REMEDY: &str = "To reverse a change of another, ask a human.";

/// What a caller does with a load that others have since relied on.
pub(super) const INPUT_IN_USE_REMEDY: &str =
    "Ask a human to undo the load, or leave the input loaded.";

/// What a caller does when a later change stands on the files of the entry.
pub(super) const REVERT_CONFLICT_REMEDY: &str = "Undo the later change to that file first; a caller that is not a \
human undoes only its own and asks a human for the rest. A change made outside this program's commands is not \
undone: make the change you want with a new command instead.";

/// A validation diagnostic may quote untrusted input.
pub(super) const INVALID_REQUEST_REMEDY: &str =
    "check the input fields against the operation schema and correct the reported violations";

/// Advice about a durable command, whether or not a later command was attempted.
pub(super) const UNWRITTEN_REMEDY: &str = "This command is recorded. Do not repeat it. An open session writes it once \
what stops it is lifted; without one, the next command on the project writes it first.";
pub(super) const PENDING_ENTRY_REMEDY: &str =
    "This command was not recorded. Resolve the earlier file change before submitting it again.";
pub(super) const NOT_MATERIALIZED_REMEDY: &str = "An open session writes it once what stops it is lifted; without one, the next command on the project writes it \
first.";

/// What ends a pending entry whose files or revision another program changed: a person chooses.
pub(super) const DIVERGENCE_REMEDY: &str = "A person ends this: close the daemon or the session that holds the \
project, then run precision recover-files to compare both versions and choose one.";

/// What a caller does when the store did not confirm an entry whose files are written.
pub(super) const UNCONFIRMED_REMEDY: &str =
    "Do not repeat the command. Reopen the project and check its status.";

/// What a caller does when the store must be opened again before it takes another write.
pub(super) const REOPEN_REMEDY: &str =
    "Reopen the project and check its status before giving the command again.";

/// Advice about the file itself, independent of whether the journal recorded a command.
pub(super) const HELD_OPEN_REMEDY: &str = "Close the program that holds the file open.";
pub(super) const READ_ONLY_REMEDY: &str = "Check the read-only attribute of the file.";
pub(super) const FILE_DENIED_REMEDY: &str =
    "Check the access rights of this account on the file and its directory.";
pub(super) const RIGHTS_NOT_CARRIED_REMEDY: &str =
    "Check the owner and the access rights of the file and of its directory.";
