use std::collections::HashSet;

use precision_attribution::{AttributionRecord, DecisionOrigin, TrackedAttribution};
use precision_binary_model::InputIdentity;
use precision_claims::{Claim, ClaimOwner, ClaimStatus};
use precision_journal::{JournalEntry, JournalError, OperationKind, Sequence};
use precision_project_format::EntityFile;

use super::history::History;
use super::hold::Hold;
use super::unfound::Unfound;
use crate::decisions::decision_owner;
use crate::{OperationError, RevertAuthor};

/// Which entries of the journal the caller of an undo or a redo may revert.
///
/// The origin is the one the request declares.
pub(super) enum Reverter {
    /// A human reverts any entry.
    Human,
    /// Any other origin reverts only what it owns.
    Owner {
        attribution: TrackedAttribution,
        claims: Box<ClaimOwner>,
    },
}

impl Reverter {
    /// The caller `who`, whose entries are recorded as `attribution`.
    pub(super) fn new(
        who: &AttributionRecord,
        attribution: TrackedAttribution,
    ) -> Result<Self, OperationError> {
        match who.decision_origin() {
            DecisionOrigin::Human => Ok(Self::Human),
            origin @ DecisionOrigin::Llm => Ok(Self::Owner {
                claims: Box::new(decision_owner(origin, attribution.clone())?),
                attribution,
            }),
        }
    }

    /// Refuses the original edit `original` when the caller may not revert it.
    pub(super) fn require_entry(&self, original: &JournalEntry) -> Result<(), OperationError> {
        if self.may_revert(original)? {
            Ok(())
        } else {
            Err(OperationError::EntryNotOwned {
                sequence: original.sequence(),
            })
        }
    }

    /// What keeps the caller from reverting `head`, the entry that stands on its own edit `original`.
    /// `files` reads the current entity files, for a revert that removes an input.
    pub(super) fn hold(
        &self,
        history: &History,
        original: Sequence,
        head: Sequence,
        files: &impl Fn() -> Result<Vec<EntityFile>, JournalError>,
    ) -> Result<Option<Hold>, OperationError> {
        let Self::Owner { claims, .. } = self else {
            return Ok(None);
        };
        let reverted = history.entry(head)?;
        if head != original && !self.may_revert(reverted)? {
            return Ok(Some(Hold::Revert {
                revert: head,
                author: RevertAuthor::of(reverted.attribution()),
            }));
        }
        Ok(Self::input_in_use(claims, reverted, files)?)
    }

    /// The entry that stands on the first edit of `candidates` the caller may revert, or why there is none.
    /// Each candidate is an original edit with the entry that stands on it, the preferred one first.
    pub(super) fn search(
        &self,
        history: &History,
        candidates: impl IntoIterator<Item = (Sequence, Sequence)>,
        files: &impl Fn() -> Result<Vec<EntityFile>, JournalError>,
    ) -> Result<Result<Sequence, Unfound>, OperationError> {
        let mut unfound = Unfound::Absent;
        for (original, head) in candidates {
            if !self.may_revert(history.entry(original)?)? {
                if unfound == Unfound::Absent {
                    unfound = Unfound::NoneOwned;
                }
                continue;
            }
            let Some(hold) = self.hold(history, original, head, files)? else {
                return Ok(Ok(head));
            };
            if !matches!(unfound, Unfound::Held { .. }) {
                unfound = Unfound::Held {
                    sequence: original,
                    hold,
                };
            }
        }
        Ok(Err(unfound))
    }

    /// The claims of others that stand on an input the revert of `reverted` removes.
    fn input_in_use(
        owner: &ClaimOwner,
        reverted: &JournalEntry,
        files: &impl Fn() -> Result<Vec<EntityFile>, JournalError>,
    ) -> Result<Option<Hold>, JournalError> {
        let Some(manifest) = reverted.manifest() else {
            return Ok(None);
        };
        let removed: Vec<InputIdentity> = manifest
            .after()
            .inputs()
            .iter()
            .filter(|input| !manifest.before().inputs().contains(input))
            .copied()
            .collect();
        if removed.is_empty() {
            return Ok(None);
        }
        let files = files()?;
        Ok(removed.into_iter().find_map(|input| {
            let claims = files
                .iter()
                .flat_map(EntityFile::claims)
                .filter(|claim| {
                    claim.status() == ClaimStatus::Active
                        && claim.content().element().input() == Some(input)
                        && !owner.owns(claim.content())
                })
                .count();
            (claims > 0).then_some(Hold::Input { input, claims })
        }))
    }

    /// Whether the caller made `entry` and owns every claim it changes.
    ///
    /// A level that records no origin leaves the source class of the changed claims to tell it.
    /// That class names the author of an edit and not of a revert, and no other file carries one.
    /// Such an entry counts as a human's.
    fn may_revert(&self, entry: &JournalEntry) -> Result<bool, OperationError> {
        let Self::Owner {
            attribution,
            claims,
        } = self
        else {
            return Ok(true);
        };
        if entry.attribution() != attribution {
            return Ok(false);
        }
        let mut changed = false;
        for change in entry.changes() {
            let before = change.before_file()?;
            let after = change.after_file()?;
            let before: HashSet<&Claim> = before.claims().iter().collect();
            let after: HashSet<&Claim> = after.claims().iter().collect();
            for claim in before.symmetric_difference(&after) {
                if !claims.owns(claim.content()) {
                    return Ok(false);
                }
                changed = true;
            }
        }
        Ok(match attribution {
            TrackedAttribution::Complete(_) | TrackedAttribution::Reduced(_) => true,
            TrackedAttribution::Minimal(_) => {
                matches!(entry.operation(), OperationKind::Edit)
                    && changed
                    && entry.manifest().is_none()
                    && entry.conflicts().is_empty()
                    && entry.merge_reviews().is_empty()
            }
        })
    }
}
