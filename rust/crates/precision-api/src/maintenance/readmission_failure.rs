use std::error::Error;

use thiserror::Error;

/// The class of cause that kept the project from opening over a lifted store.
///
/// The class is what a client may be told: it names the layer that failed and carries no path, no store content and
/// no text of the cause. The cause itself stays on the failure as its source, for the process that holds the store to
/// log with its whole chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadmissionFailureClass {
    /// The opening could not begin: the repository or the settings it needs could not be prepared.
    Preparation,
    /// The project refused to open over the store: its manifest, its journal or its derived state.
    Project,
    /// The project opened, and the session that serves it could not be set up.
    Session,
    /// Another process holds the project, or the store was already released.
    StoreHeld,
    /// The opening ended without an answer, because the thread that ran it panicked or was cancelled.
    Unfinished,
}

impl ReadmissionFailureClass {
    /// The stable name of the class.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Preparation => "preparation",
            Self::Project => "project",
            Self::Session => "session",
            Self::StoreHeld => "store-held",
            Self::Unfinished => "unfinished",
        }
    }

    /// What the class says happened, without any detail of the cause.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Preparation => "the opening could not be prepared",
            Self::Project => "the project refused to open",
            Self::Session => "the session over the project could not be set up",
            Self::StoreHeld => "another process holds the project",
            Self::Unfinished => "the opening ended without an answer",
        }
    }
}

/// Why the project did not open over a lifted store.
///
/// The display is the class and nothing of the cause; the cause is the source of the failure and keeps its own chain,
/// so a logger that walks the sources reports everything and a client that reads the display learns nothing a path or
/// a stored value could carry.
#[derive(Debug, Error)]
#[error("the project cannot be opened over the lifted store: {}", class.description())]
pub struct ReadmissionFailure {
    class: ReadmissionFailureClass,
    #[source]
    source: Option<Box<dyn Error + Send + Sync>>,
}

impl ReadmissionFailure {
    /// A failure of class `class` caused by `source`.
    #[must_use]
    pub fn new(class: ReadmissionFailureClass, source: impl Error + Send + Sync + 'static) -> Self {
        Self {
            class,
            source: Some(Box::new(source)),
        }
    }

    /// The failure of an opening that ended without an answer, `detail` being what the runtime reported.
    #[must_use]
    pub fn unfinished(detail: String) -> Self {
        Self::new(
            ReadmissionFailureClass::Unfinished,
            UnfinishedOpening { detail },
        )
    }

    /// The class of the cause.
    #[must_use]
    pub const fn class(&self) -> ReadmissionFailureClass {
        self.class
    }
}

/// What the runtime reported of an opening that ended without an answer.
#[derive(Debug, Error)]
#[error("the opening ended without an answer: {detail}")]
struct UnfinishedOpening {
    detail: String,
}
