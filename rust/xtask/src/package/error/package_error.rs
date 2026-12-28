use std::{io, path::PathBuf, process::ExitStatus};

use cargo_metadata::PackageId;
use precision_bounded_text::TextValueError;
use precision_build_provenance::{BuildIdentity, BuildTarget};
use precision_project_format::RecordError;
use thiserror::Error;

/// A production transaction could not produce a qualified complete bundle.
#[derive(Debug, Error)]
pub enum PackageError {
    /// The host has no qualified native execution route.
    #[error("this host has no qualified production runner")]
    UnsupportedHost,
    /// The requested target differs from the qualified native host.
    #[error("target {requested} requires a qualified runner; native target is {native}")]
    CrossTarget {
        /// Operator-selected compiler target.
        requested: BuildTarget,
        /// Qualified executing host target.
        native: BuildTarget,
    },
    /// System entropy did not successfully fill a transaction marker.
    #[error("the production build instance could not be issued")]
    Entropy(#[source] getrandom::Error),
    /// A bounded domain value was refused.
    #[error("the package value is invalid")]
    Text(#[from] TextValueError),
    /// Cargo workspace metadata could not be acquired.
    #[error("the package metadata cannot be acquired")]
    Metadata(#[from] cargo_metadata::Error),
    /// The declared workspace recipe is missing.
    #[error("the workspace packaging recipe is missing")]
    RecipeMissing,
    /// The workspace recipe is malformed.
    #[error("the workspace packaging recipe is malformed")]
    RecipeMalformed(#[source] serde_json::Error),
    /// The declared package manifest is not one workspace package.
    #[error("the packaging manifest {} is not a workspace package", manifest.display())]
    PackageMissing {
        /// Declared production manifest.
        manifest: PathBuf,
    },
    /// The declared application bin is not one production target.
    #[error("the packaging binary {binary} is not a package target")]
    BinaryMissing {
        /// Declared production target name.
        binary: super::super::values::CargoName,
    },
    /// The application has no resolved feature node.
    #[error("package {package} has no feature resolution")]
    ResolutionMissing {
        /// Exact Cargo package identifier.
        package: PackageId,
    },
    /// An actual filesystem operation failed.
    #[error("the packaging path {} cannot be handled", path.display())]
    Io {
        /// Filesystem operation target.
        path: PathBuf,
        /// Native operation failure.
        #[source]
        source: io::Error,
    },
    /// The Cargo build process could not start.
    #[error("the production compiler could not start")]
    CompilerLaunch(#[source] io::Error),
    /// Cargo's actual process exit rejected the build.
    #[error("the production compiler exited with {status}")]
    CompilerExit {
        /// Actual compiler process status.
        status: ExitStatus,
        /// Complete native compiler message stream.
        stdout: Vec<u8>,
        /// Typed message decoding refusal accompanying the native failure.
        #[source]
        message_error: Option<serde_json::Error>,
    },
    /// A typed Cargo message could not be read.
    #[error("a production compiler message cannot be read")]
    CompilerMessage(#[from] serde_json::Error),
    /// The last typed Cargo message is not successful `BuildFinished`.
    #[error("the production compiler supplied no successful final build message")]
    BuildNotFinished,
    /// No exact current production artifact was emitted.
    #[error("the production compiler emitted no qualified application artifact")]
    ArtifactMissing,
    /// More than one exact production artifact was emitted.
    #[error("the production compiler emitted ambiguous application artifacts")]
    ArtifactAmbiguous,
    /// An artifact was reused despite the private transaction namespace.
    #[error("the production application artifact is stale")]
    ArtifactFresh,
    /// The selected artifact is outside the controlled target namespace.
    #[error("the application artifact {} escapes its build namespace", path.display())]
    ArtifactOutside {
        /// Resolved artifact outside the transaction.
        path: PathBuf,
    },
    /// The selected artifact has no executable filename.
    #[error("the application artifact {} has no filename", path.display())]
    ArtifactFilename {
        /// Resolved artifact without a filename.
        path: PathBuf,
    },
    /// An identity diagnostic could not start.
    #[error("the identity diagnostic {} could not start", path.display())]
    DiagnosticLaunch {
        /// Executable selected for validation.
        path: PathBuf,
        /// Native process launch failure.
        #[source]
        source: io::Error,
    },
    /// An actual identity diagnostic failed.
    #[error("the identity diagnostic {} exited with {status}", path.display())]
    DiagnosticExit {
        /// Executable selected for validation.
        path: PathBuf,
        /// Actual diagnostic process status.
        status: ExitStatus,
        /// Retained native diagnostic output.
        stderr: Vec<u8>,
    },
    /// An identity diagnostic did not return a canonical native identity.
    #[error("the identity diagnostic {} returned an invalid record", path.display())]
    DiagnosticRecord {
        /// Executable selected for validation.
        path: PathBuf,
        /// Canonical codec refusal.
        #[source]
        source: RecordError,
    },
    /// The executing artifact reports another compiled identity.
    #[error("the executing artifact {} reports another identity", path.display())]
    DiagnosticIdentity {
        /// Executable selected for validation.
        path: PathBuf,
        /// Issued transaction identity.
        expected: Box<BuildIdentity>,
        /// Actual executing identity.
        found: Box<BuildIdentity>,
    },
    /// The final provenance manifest cannot be encoded.
    #[error("the production provenance cannot be encoded")]
    ManifestEncoding(#[source] RecordError),
}
