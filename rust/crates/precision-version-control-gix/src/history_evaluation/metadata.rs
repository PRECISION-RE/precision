use gix::ObjectId;
use precision_version_control::{
    CommitIdentity, CommitMetadata, CommitSignature, CommitTime, PrecisionTrailers, RevisionId,
    VersionControlError,
};

use crate::repository::GixVersionControl;

impl GixVersionControl {
    /// Original commit metadata without identity or message substitution.
    pub(crate) fn historical_metadata(
        &self,
        revision: &RevisionId,
    ) -> Result<CommitMetadata, VersionControlError> {
        Self::metadata_of(&self.repo(), Self::object_id(revision)?)
    }

    /// Decodes the complete graph and original signatures of one commit.
    pub(super) fn metadata_of(
        repo: &gix::Repository,
        id: ObjectId,
    ) -> Result<CommitMetadata, VersionControlError> {
        let commit = repo
            .find_commit(id)
            .map_err(|error| VersionControlError::git("read a historical commit", error))?;
        let decoded = commit
            .decode()
            .map_err(|error| VersionControlError::git("decode a historical commit", error))?;
        let message = std::str::from_utf8(decoded.message.as_ref()).map_err(|error| {
            VersionControlError::git("decode a historical commit message", error)
        })?;
        Ok(CommitMetadata::builder()
            .id(Self::revision(id)?)
            .tree(Self::revision(decoded.tree())?)
            .parents(
                decoded
                    .parents()
                    .map(Self::revision)
                    .collect::<Result<Vec<_>, _>>()?,
            )
            .author(signature(decoded.author.as_ref())?)
            .committer(signature(decoded.committer.as_ref())?)
            .trailers(PrecisionTrailers::of_message(message)?)
            .build())
    }
}

fn signature(bytes: &[u8]) -> Result<CommitSignature, VersionControlError> {
    let signature = gix::actor::SignatureRef::from_bytes(bytes)
        .map_err(|error| VersionControlError::git("decode a historical signature", error))?;
    let name = std::str::from_utf8(signature.name.as_ref())
        .map_err(|error| VersionControlError::git("decode a historical identity name", error))?;
    let email = std::str::from_utf8(signature.email.as_ref())
        .map_err(|error| VersionControlError::git("decode a historical identity email", error))?;
    let identity = CommitIdentity::new(name, email)
        .map_err(|error| VersionControlError::git("validate a historical identity", error))?;
    let time = signature
        .time()
        .map_err(|error| VersionControlError::git("decode a historical signature time", error))?;
    Ok(CommitSignature::builder()
        .identity(identity)
        .time(
            CommitTime::builder()
                .seconds_since_unix_epoch(time.seconds)
                .offset_seconds(time.offset)
                .build(),
        )
        .build())
}
