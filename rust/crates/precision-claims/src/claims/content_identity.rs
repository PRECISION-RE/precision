use std::{error::Error, ops::ControlFlow};

use crate::ClaimId;

use super::{constants::CLAIM_ID_DOMAIN, id_hasher::IdHasher};

/// Semantic fields shared by owned and scoped `ClaimContent` identity consumers.
pub(super) trait ContentIdentity {
    /// Original source or resource refusal.
    type Error: Error + 'static;
    /// Stop the representation can report, uninhabited for owned content.
    type Stop;
    /// Runs the complete hash inside the representation's identity frame.
    fn with_frame(
        &self,
        hash: impl FnOnce() -> Result<ControlFlow<Self::Stop, ClaimId>, Self::Error>,
    ) -> Result<ControlFlow<Self::Stop, ClaimId>, Self::Error>;
    /// Normalized fact identity of the assertion.
    fn append_fact(&self, hasher: &mut IdHasher) -> Result<ControlFlow<Self::Stop>, Self::Error>;
    /// Typed assertion payload within its identified fact component.
    fn append_value(&self, hasher: &mut IdHasher) -> Result<ControlFlow<Self::Stop>, Self::Error>;
    /// Original semantic source class.
    fn append_source_class(
        &self,
        hasher: &mut IdHasher,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error>;
    /// Producing name and version.
    fn append_producer(
        &self,
        hasher: &mut IdHasher,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error>;
    /// Tracking level and its retained attribution fields.
    fn append_attribution(
        &self,
        hasher: &mut IdHasher,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error>;
    /// Original evidence classification.
    fn append_evidence(
        &self,
        hasher: &mut IdHasher,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error>;
    /// Optional evidence detail with its presence marker.
    fn append_detail(&self, hasher: &mut IdHasher) -> Result<ControlFlow<Self::Stop>, Self::Error>;
    /// Complete canonical dependency sequence.
    fn append_dependencies(
        &self,
        hasher: &mut IdHasher,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error>;
    /// Explicit normalized anchor, excluding the inferred effective anchor.
    fn append_anchor(&self, hasher: &mut IdHasher) -> Result<ControlFlow<Self::Stop>, Self::Error>;
    /// Decision scope and predecessors, excluding examined analysis.
    fn append_decision(
        &self,
        hasher: &mut IdHasher,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error>;
}

/// Complete typed `ClaimContent` frame, independent of its retained representation.
///
/// # Errors
/// Original field, source, replay or resource refusal.
pub(super) fn content_id<Content: ContentIdentity>(
    content: &Content,
) -> Result<ControlFlow<Content::Stop, ClaimId>, Content::Error> {
    content.with_frame(|| content_id_in_frame(content))
}

/// Runs the common identity order when the representation already owns its hash state.
pub(super) fn content_id_in_frame<Content: ContentIdentity>(
    content: &Content,
) -> Result<ControlFlow<Content::Stop, ClaimId>, Content::Error> {
    let mut hasher = IdHasher::new(CLAIM_ID_DOMAIN);
    macro_rules! append {
        ($method:ident) => {
            if let ControlFlow::Break(stop) = content.$method(&mut hasher)? {
                return Ok(ControlFlow::Break(stop));
            }
        };
    }
    append!(append_fact);
    append!(append_value);
    append!(append_source_class);
    append!(append_producer);
    append!(append_attribution);
    append!(append_evidence);
    append!(append_detail);
    append!(append_dependencies);
    append!(append_anchor);
    append!(append_decision);
    Ok(ControlFlow::Continue(ClaimId::from_digest(hasher.finish())))
}
