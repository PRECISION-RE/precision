use std::ops::ControlFlow;

use super::replay_sealed::Sealed;
use super::scoped_replay::scoped_replay;
use super::{
    SourceObjectProvider, SourceOccurrence, SourceReplay, SourceReplayToken, SourceValue,
    SourceVisitor,
};
use crate::WireText;

/// Opaque member view whose replay authority belongs to this live scope.
#[derive(Debug)]
pub struct SourceObject<'provider> {
    provider: &'provider dyn SourceObjectProvider,
}

impl<'provider> SourceObject<'provider> {
    pub(super) fn provider(&self) -> &dyn SourceObjectProvider {
        self.provider
    }

    pub(super) fn new(provider: &'provider dyn SourceObjectProvider) -> Self {
        Self { provider }
    }

    /// The provider can end each member-position step before its value is visited.
    #[must_use]
    pub fn can_step_members(&self) -> bool {
        self.provider.can_step_members()
    }

    /// Whether a validated member path can be replayed directly in this object's source.
    #[must_use]
    pub fn can_replay_member_paths(&self) -> bool {
        self.provider.can_replay_member_paths()
    }

    /// Whether the original provider observed the complete path during source validation.
    #[must_use]
    pub fn has_observed_text_path(&self, path: &[&str]) -> bool {
        !path.is_empty()
            && self.can_replay_member_paths()
            && self.provider.has_observed_text_path(path)
    }

    /// Visits one observed text leaf synchronously, on the original source and account.
    ///
    /// The caller owns the callback workspace. The provider checks the original source
    /// before and after delivering the leaf. Unobserved paths stop before delivery.
    pub fn visit_observed_text_path(
        &self,
        path: &[&str],
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        if self.has_observed_text_path(path) {
            self.provider.visit_verified_member_path(path, visitor)
        } else {
            ControlFlow::Break(())
        }
    }

    /// Storage for building and retaining a verified member path and its optional result.
    #[must_use]
    pub const fn verified_member_path_workspace_bytes() -> usize {
        size_of::<VerifiedMemberPath<'_>>() + size_of::<Option<VerifiedMemberPath<'_>>>()
    }

    /// A source value that reopens a nonempty member path of this same object.
    ///
    /// The caller validates the whole declaration before selecting a path. This interface
    /// does not check duplicates. Missing members and nonobject intermediate values are null.
    /// An unsupported provider or empty path returns `None` without opening the source.
    /// The caller admits the path wrapper and its result before constructing it.
    pub fn verified_member_path<'call>(
        &'call self,
        path: &'call [&'call str],
    ) -> Option<impl SourceValue + 'call> {
        (self.can_replay_member_paths() && !path.is_empty()).then_some(VerifiedMemberPath {
            provider: self.provider,
            path,
        })
    }

    /// Projects members excluding every decoded match of one name.
    /// Replay authority belongs to the derived live scope.
    pub fn visit_source_without_member(
        &self,
        excluded: &str,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        super::container_projection::filtered_source_object_root(self.provider, excluded, visitor)
    }

    /// Stops before the next member when the callback breaks.
    pub fn visit_source_members(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, &dyn SourceValue) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.visit_member_occurrences(&mut |name, occurrence| visitor(name, &occurrence))
    }

    /// Supplies replay authority scoped to this same enclosing container view.
    pub fn visit_member_occurrences<'source>(
        &'source self,
        visitor: &mut dyn FnMut(WireText<'_>, SourceOccurrence<'source>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.provider.visit_member_positions(&mut |name, position| {
            visitor(name, SourceOccurrence::at(self, position))
        })
    }
}

#[derive(Debug)]
struct VerifiedMemberPath<'call> {
    provider: &'call dyn SourceObjectProvider,
    path: &'call [&'call str],
}

impl SourceValue for VerifiedMemberPath<'_> {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        self.provider.visit_verified_member_path(self.path, visitor)
    }
}

impl Sealed for SourceObject<'_> {}
impl SourceReplay for SourceObject<'_> {
    fn buffered_consumption(&self) -> crate::BufferedConsumption {
        self.provider.buffered_consumption()
    }

    fn inherited_normalization(&self) -> Option<crate::BufferedNormalization<'_>> {
        self.provider
            .buffered_normalization()?
            .forward(self.provider, self)
    }

    fn visit_staged_source_position(
        &self,
        replay: SourceReplayToken<'_>,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::ProjectionError> {
        super::scoped_fallible_replay::scoped_fallible_replay(self, &replay, |position| {
            self.provider
                .visit_staged_source_position(position, visitor)
        })
    }

    fn visit_buffered_source_position(
        &self,
        replay: SourceReplayToken<'_>,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, super::BufferedSourceError> {
        super::scoped_fallible_replay::scoped_fallible_replay(self, &replay, |position| {
            self.provider
                .visit_buffered_source_position(position, visitor)
        })
    }

    fn visit_source_position(
        &self,
        replay: SourceReplayToken<'_>,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        scoped_replay(self, self.provider, &replay, visitor)
    }
}
