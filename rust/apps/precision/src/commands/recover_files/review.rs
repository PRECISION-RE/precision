use std::path::PathBuf;

use precision_binary_model::InputIdentity;
use precision_bounded_text::BoundedText;
use precision_project::{DivergedFile, PendingDivergence};
use serde::Serialize;

/// Local diagnostic output. Borrow both sets of bytes until the record has been written.
#[derive(Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub(super) enum RecoveryRecord<'a> {
    Clear,
    Pending {
        reviewed: InputIdentity,
        sequence: String,
        recorded_base: Option<&'a str>,
        current_base: Option<&'a str>,
        files: Vec<FileReview<'a>>,
    },
    Resolved {
        reviewed: InputIdentity,
        kept: &'a [PathBuf],
    },
}

impl<'a> RecoveryRecord<'a> {
    pub(super) fn inspection(pending: Option<&'a PendingDivergence>) -> Self {
        let Some(pending) = pending else {
            return Self::Clear;
        };
        Self::Pending {
            reviewed: pending.identity(),
            sequence: pending.sequence().to_string(),
            recorded_base: pending.recorded_base().map(BoundedText::as_str),
            current_base: pending.current_base().map(BoundedText::as_str),
            files: pending.files().iter().map(FileReview::from).collect(),
        }
    }
}

#[derive(Serialize)]
pub(super) struct FileReview<'a> {
    path: String,
    tree: Option<Contents<'a>>,
    recorded: Option<Contents<'a>>,
}

impl<'a> From<&'a DivergedFile> for FileReview<'a> {
    fn from(file: &'a DivergedFile) -> Self {
        Self {
            path: file.file().relative_path(),
            tree: file.tree().map(Contents::from),
            recorded: file.recorded().map(Contents::from),
        }
    }
}

/// Preserve non-text edits exactly. Lossy conversion would let two different saves look identical.
#[derive(Serialize)]
#[serde(untagged)]
enum Contents<'a> {
    Text(&'a str),
    Bytes(&'a [u8]),
}

impl<'a> From<&'a [u8]> for Contents<'a> {
    fn from(bytes: &'a [u8]) -> Self {
        std::str::from_utf8(bytes).map_or(Self::Bytes(bytes), Self::Text)
    }
}
