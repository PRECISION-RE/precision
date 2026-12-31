use std::error::Error;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use thiserror::Error;

use super::account_id_error::AccountIdError;

/// Why the local endpoint could not be bound, published, reached or trusted.
///
/// The three outcomes a client meets when the project is held by another process are distinct variants:
/// [`TransportError::NoDaemon`], [`TransportError::LockHeldByAnotherAccount`] and
/// [`TransportError::EndpointUnreachable`].
#[derive(Debug, Error)]
pub enum TransportError {
    /// The directory of the endpoint could not be prepared.
    #[error("could not prepare the endpoint directory {}", path.display())]
    Directory {
        /// The directory.
        path: PathBuf,
        /// What the file system reported.
        #[source]
        source: io::Error,
    },
    /// The path of the project cannot be resolved, so the folder of its endpoint cannot be named.
    #[error("could not resolve the project folder {}", path.display())]
    ProjectPath {
        /// The project.
        path: PathBuf,
        /// What the file system reported.
        #[source]
        source: io::Error,
    },
    /// The directory of the endpoint exists but another account owns it or can enter it.
    #[error("the endpoint directory {} is not private to this account", path.display())]
    DirectoryNotPrivate {
        /// The directory.
        path: PathBuf,
    },
    /// The security handle could not be opened.
    #[cfg(windows)]
    #[error("could not open a security handle for {}", path.display())]
    SecurityOpen {
        /// The file-system object.
        path: PathBuf,
        /// What the system reported.
        #[source]
        source: io::Error,
    },
    /// The security descriptor could not be inspected.
    #[cfg(windows)]
    #[error("could not inspect the security of {}", path.display())]
    SecurityRead {
        /// The file-system object.
        path: PathBuf,
        /// What the system reported.
        #[source]
        source: io::Error,
    },
    /// The security descriptor could not be restricted.
    #[cfg(windows)]
    #[error("could not restrict the security of {}", path.display())]
    SecurityWrite {
        /// The file-system object.
        path: PathBuf,
        /// What the system reported.
        #[source]
        source: io::Error,
    },
    /// The file-system object belongs to another account.
    #[cfg(windows)]
    #[error("another account owns {}", path.display())]
    SecurityOwnerMismatch {
        /// The file-system object.
        path: PathBuf,
    },
    /// A folder or a record Precision keeps no longer has the access list it is given.
    #[cfg(windows)]
    #[error("the access list of {} is not the one Precision sets, which admits this account alone", path.display())]
    SecurityAccessMismatch {
        /// The file-system object.
        path: PathBuf,
    },
    /// The folder above the private location lets another identity change what Precision would keep below it.
    #[cfg(windows)]
    #[error("the access list of {} grants another identity a right to change it or what is made in it", path.display())]
    ParentOpenToOthers {
        /// The folder above the private location.
        path: PathBuf,
    },
    /// The access list of the folder above the private location holds what cannot be judged.
    #[cfg(windows)]
    #[error("the access list of {} holds entries Precision cannot judge", path.display())]
    ParentAccessUnjudged {
        /// The folder above the private location.
        path: PathBuf,
    },
    /// The discretionary access list inherits rules from its parent.
    #[cfg(windows)]
    #[error("the access list is not protected at {}", path.display())]
    SecurityAclUnprotected {
        /// The file-system object.
        path: PathBuf,
    },
    /// The file-system object redirects access to another location.
    #[cfg(windows)]
    #[error("a reparse point is refused at {}", path.display())]
    SecurityReparsePoint {
        /// The file-system object.
        path: PathBuf,
    },
    /// The system names no directory private to the user to publish the endpoint in.
    #[error("the system names no directory private to the user to publish the endpoint in")]
    NoPrivateLocation,
    /// The account of the process is not an account identifier this program accepts.
    #[error("the account of the process is refused")]
    AccountRefused(#[source] AccountIdError),
    /// The token of the process could not be read.
    #[cfg(windows)]
    #[error("could not read the user of the token of the process")]
    AccountRead(#[source] win_security_identifier::TokenError),
    /// The security identifier of the user is not exactly one security identifier.
    #[cfg(windows)]
    #[error("the security identifier of the user is refused")]
    SecurityIdentifierRefused(#[source] super::security_identifier_error::SecurityIdentifierError),
    /// The system gave no random bytes.
    #[error("the system gave no random bytes for the endpoint")]
    Random(#[source] getrandom::Error),
    /// The endpoint could not be bound.
    #[error("could not bind the endpoint {name}")]
    Bind {
        /// The name of the endpoint.
        name: String,
        /// What the system reported.
        #[source]
        source: io::Error,
    },
    /// The text of the security descriptor of the endpoint holds a nul character.
    #[cfg(windows)]
    #[error("the security descriptor of the endpoint cannot be written as wide text")]
    DescriptorText(#[source] widestring::error::ContainsNul<u16>),
    /// The system rejected the security descriptor of the endpoint.
    #[cfg(windows)]
    #[error("the system rejected the security descriptor of the endpoint")]
    DescriptorRejected(#[source] io::Error),
    /// The record of the endpoint could not be written as JSON.
    #[error("the endpoint record cannot be written as JSON")]
    RecordNotSerializable(#[source] serde_json::Error),
    /// The record of the endpoint could not be written.
    #[error("could not publish the endpoint record {}", path.display())]
    PublishRecord {
        /// The file.
        path: PathBuf,
        /// What the file system reported.
        #[source]
        source: io::Error,
    },
    /// The record of the endpoint could not be read.
    #[error("could not read the endpoint record {}", path.display())]
    ReadRecord {
        /// The file.
        path: PathBuf,
        /// What the file system reported.
        #[source]
        source: io::Error,
    },
    /// The published path does not identify the freshly written record object.
    #[cfg(windows)]
    #[error("the endpoint record was replaced during publication at {}", path.display())]
    RecordReplaced {
        /// The published record.
        path: PathBuf,
    },
    /// The record of the endpoint is longer than any record this program writes.
    #[error("the endpoint record {} is longer than a record can be", path.display())]
    RecordTooLarge {
        /// The file.
        path: PathBuf,
    },
    /// The record of the endpoint is not a record this program writes.
    #[error("the endpoint record {} is not a record this program writes", path.display())]
    RecordNotJson {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        #[source]
        source: serde_json::Error,
    },
    /// The record names no project, so it cannot be told whose daemon it leads to.
    #[error("the endpoint record {} names no project: an older build of precision wrote it", path.display())]
    RecordOfAnOlderBuild {
        /// The file.
        path: PathBuf,
    },
    /// The record leads to the daemon of another project.
    #[error("the endpoint record {} is the one of another project", path.display())]
    RecordOfAnotherProject {
        /// The file.
        path: PathBuf,
    },
    /// The endpoint nonce has a different encoded length from the protocol's nonce.
    #[error("the nonce in {} has {actual} bytes; expected {expected}", path.display())]
    RecordNonceLengthMismatch {
        /// The file.
        path: PathBuf,
        /// The encoded nonce length in bytes.
        actual: usize,
        /// The required encoded nonce length in bytes.
        expected: usize,
    },
    /// The endpoint nonce contains a non-hexadecimal character.
    #[error("the nonce in {} contains the forbidden character {character:?}", path.display())]
    RecordNonceForbiddenCharacter {
        /// The file.
        path: PathBuf,
        /// The first character outside the hexadecimal alphabet.
        character: char,
    },
    /// The process accepting connections stopped because the listener kept failing.
    #[error("the endpoint listener failed repeatedly")]
    Accept {
        /// The last failure.
        #[source]
        source: io::Error,
    },
    /// No endpoint is published: no daemon serves the project.
    #[error("no daemon serves the project for this account: no endpoint is published at {}", path.display())]
    NoDaemon {
        /// The record that is absent.
        path: PathBuf,
    },
    /// The daemon that holds the project runs under another account.
    #[error("the project is held by a daemon of another account")]
    LockHeldByAnotherAccount,
    /// The endpoint is published by an account the client is, but nothing answers there.
    #[error("the endpoint {name} is published but cannot be reached")]
    EndpointUnreachable {
        /// The name of the endpoint.
        name: String,
        /// What the system reported.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    /// What answers at the endpoint gave no proof in the time a daemon has for it.
    #[error("the endpoint {name} did not prove it is its daemon within {limit:?}")]
    ProofTimedOut {
        /// The name of the endpoint.
        name: String,
        /// The time a daemon has to prove itself.
        limit: Duration,
    },
    /// What answers at the endpoint did not prove it is the daemon that published it.
    #[error("what answers at the endpoint {name} did not prove it is the daemon that published it")]
    AssociationNotVerified {
        /// The name of the endpoint.
        name: String,
    },
}
