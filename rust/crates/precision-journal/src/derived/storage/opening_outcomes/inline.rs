use std::{num::NonZeroU8, ops::ControlFlow};

use precision_claims::NamespaceId;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::super::cursor::namespace_from_digest;
use super::super::editions::{CompactScopedOutcome, INLINE_OUTCOMES, ScopedOutcome};
use super::super::keys::NAMESPACE_KEY_LEN;
use crate::derived::isolation_buffer::grow_projection_checked;
use crate::{DerivedError, JournalError};

const NAMESPACES: usize = 4;
const COMPACT_SCOPES: usize = NAMESPACES * INLINE_OUTCOMES;
const WIDE_SCOPES: usize = 8;
const SCOPES: usize = COMPACT_SCOPES + WIDE_SCOPES;
const ENTRIES: usize = NAMESPACES * SCOPES;
const _: () = assert!(ENTRIES <= u8::MAX as usize);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Entry(NonZeroU8);

impl Entry {
    fn new(namespace: usize, scope: usize) -> Option<Self> {
        if namespace >= NAMESPACES || scope >= SCOPES {
            return None;
        }
        let index = u8::try_from(namespace * SCOPES + scope + 1).ok()?;
        NonZeroU8::new(index).map(Self)
    }

    fn indices(self) -> (usize, usize) {
        let index = usize::from(self.0.get() - 1);
        (index / SCOPES, index % SCOPES)
    }
}

enum ScopeInsertion {
    Known(usize),
    Compact(usize, CompactScopedOutcome),
    Wide(usize, ScopedOutcome),
}

impl ScopeInsertion {
    fn index(&self) -> usize {
        match self {
            Self::Known(index) | Self::Compact(index, _) => *index,
            Self::Wide(index, _) => COMPACT_SCOPES + *index,
        }
    }

    fn additional_bytes(&self) -> usize {
        match self {
            Self::Known(_) => 0,
            Self::Compact(..) => size_of::<CompactScopedOutcome>(),
            Self::Wide(..) => size_of::<ScopedOutcome>(),
        }
    }
}

struct ScopeSlots {
    compact: [Option<CompactScopedOutcome>; COMPACT_SCOPES],
    wide: [Option<ScopedOutcome>; WIDE_SCOPES],
}

impl ScopeSlots {
    const PAYLOAD: usize = COMPACT_SCOPES * size_of::<CompactScopedOutcome>()
        + WIDE_SCOPES * size_of::<ScopedOutcome>();

    const fn new() -> Self {
        Self {
            compact: [None; COMPACT_SCOPES],
            wide: [None; WIDE_SCOPES],
        }
    }

    fn prepare(&self, scope: ScopedOutcome) -> Option<ScopeInsertion> {
        fn locate<T: Eq>(slots: &[Option<T>], scope: &T) -> Option<(usize, bool)> {
            slots
                .iter()
                .position(|candidate| candidate.as_ref() == Some(scope))
                .map(|index| (index, true))
                .or_else(|| {
                    slots
                        .iter()
                        .position(Option::is_none)
                        .map(|index| (index, false))
                })
        }
        match scope.compact() {
            Some(compact) => match locate(&self.compact, &compact)? {
                (index, true) => Some(ScopeInsertion::Known(index)),
                (index, false) => Some(ScopeInsertion::Compact(index, compact)),
            },
            None => match locate(&self.wide, &scope)? {
                (index, true) => Some(ScopeInsertion::Known(COMPACT_SCOPES + index)),
                (index, false) => Some(ScopeInsertion::Wide(index, scope)),
            },
        }
    }

    fn get(&self, index: usize) -> Option<ScopedOutcome> {
        if let Some(wide) = index.checked_sub(COMPACT_SCOPES) {
            self.wide.get(wide).copied().flatten()
        } else {
            self.compact.get(index).copied().flatten().map(Into::into)
        }
    }

    fn set_first(&mut self, scope: ScopedOutcome) -> usize {
        if let Some(compact) = scope.compact() {
            let [first, ..] = &mut self.compact;
            *first = Some(compact);
            0
        } else {
            let [first, ..] = &mut self.wide;
            *first = Some(scope);
            COMPACT_SCOPES
        }
    }

    fn install(&mut self, selected: &ScopeInsertion) -> Option<()> {
        match *selected {
            ScopeInsertion::Known(_) => {}
            ScopeInsertion::Compact(index, scope) => *self.compact.get_mut(index)? = Some(scope),
            ScopeInsertion::Wide(index, scope) => *self.wide.get_mut(index)? = Some(scope),
        }
        Some(())
    }

    fn payload(&self) -> usize {
        self.compact.iter().flatten().count() * size_of::<CompactScopedOutcome>()
            + self.wide.iter().flatten().count() * size_of::<ScopedOutcome>()
    }

    const fn scope_bytes(scope: &ScopedOutcome) -> usize {
        if scope.compact().is_some() {
            size_of::<CompactScopedOutcome>()
        } else {
            size_of::<ScopedOutcome>()
        }
    }
}

/// Small sets share identical scope data and namespace digests.
pub(super) struct InlineOutcomes {
    namespaces: [Option<NamespaceId>; NAMESPACES],
    scopes: ScopeSlots,
    entries: [Option<Entry>; ENTRIES],
    namespace_count: u8,
    entry_count: u8,
}

impl InlineOutcomes {
    pub(super) const STORAGE_PAYLOAD: usize =
        NAMESPACES * size_of::<NamespaceId>() + ScopeSlots::PAYLOAD + ENTRIES * size_of::<Entry>();
    pub(super) const fn first_payload(scope: &ScopedOutcome) -> u64 {
        (size_of::<NamespaceId>() + size_of::<Entry>() + ScopeSlots::scope_bytes(scope)) as u64
    }

    #[expect(
        clippy::expect_used,
        reason = "the first entry only addresses offset zero in either fixed dictionary"
    )]
    pub(super) fn first(namespace: NamespaceId, scope: ScopedOutcome) -> Self {
        let mut inline = Self {
            namespaces: [None; NAMESPACES],
            scopes: ScopeSlots::new(),
            entries: [None; ENTRIES],
            namespace_count: 1,
            entry_count: 1,
        };
        let [first_namespace, ..] = &mut inline.namespaces;
        *first_namespace = Some(namespace);
        let index = inline.scopes.set_first(scope);
        let [first_entry, ..] = &mut inline.entries;
        *first_entry =
            Some(Entry::new(0, index).expect("the first scope belongs to the dictionary"));
        inline
    }

    pub(super) const fn len(&self) -> usize {
        self.entry_count as usize
    }

    pub(super) fn retained_payload(&self) -> u64 {
        (usize::from(self.namespace_count) * size_of::<NamespaceId>()
            + self.scopes.payload()
            + self.len() * size_of::<Entry>()) as u64
    }

    pub(super) fn fields(&self) -> impl Iterator<Item = (&NamespaceId, ScopedOutcome)> {
        (0..self.len()).map(|index| self.fields_at(index))
    }

    pub(super) fn fields_at(&self, index: usize) -> (&NamespaceId, ScopedOutcome) {
        let entry = self.entries.get(index).copied().flatten();
        Self::require_entry(&self.namespaces, &self.scopes, entry)
    }

    #[expect(
        clippy::expect_used,
        reason = "the entry and both dictionary references are installed together"
    )]
    fn require_entry<'a>(
        namespaces: &'a [Option<NamespaceId>; NAMESPACES],
        scopes: &ScopeSlots,
        entry: Option<Entry>,
    ) -> (&'a NamespaceId, ScopedOutcome) {
        let resolve = || {
            let (namespace, scope) = entry?.indices();
            Some((namespaces.get(namespace)?.as_ref()?, scopes.get(scope)?))
        };
        resolve().expect("an inline entry must name its admitted namespace and scope")
    }

    #[expect(
        clippy::expect_used,
        reason = "entry_count advances only after a bounded insertion succeeds"
    )]
    pub(super) fn order(&mut self) {
        let namespaces = &self.namespaces;
        let scopes = &self.scopes;
        self.entries
            .get_mut(..usize::from(self.entry_count))
            .expect("the admitted entry count fits the inline table")
            .sort_unstable_by(|left, right| {
                let left = Self::require_entry(namespaces, scopes, *left);
                let right = Self::require_entry(namespaces, scopes, *right);
                left.cmp(&right)
            });
    }

    /// False leaves both the admitted state and the new scope unchanged.
    pub(super) fn push<A>(
        &mut self,
        namespace: &[u8; NAMESPACE_KEY_LEN],
        scope: ScopedOutcome,
        grant: &mut MemoryReservation<'_, '_, A>,
    ) -> Result<ControlFlow<(), bool>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let invalid = || JournalError::from(DerivedError::UnreportedSourceInspection);
        let known_namespace = self
            .namespaces
            .get(..usize::from(self.namespace_count))
            .ok_or_else(invalid)?
            .iter()
            .position(|candidate| {
                candidate
                    .as_ref()
                    .is_some_and(|candidate| candidate.identity_ref().digest() == namespace)
            });
        let Some(selected) = self.scopes.prepare(scope) else {
            return Ok(ControlFlow::Continue(false));
        };
        let namespace_index = known_namespace.unwrap_or(usize::from(self.namespace_count));
        let next = self.len();
        if namespace_index == self.namespaces.len() {
            return Ok(ControlFlow::Continue(false));
        }
        let entry = Entry::new(namespace_index, selected.index()).ok_or_else(invalid)?;
        if known_namespace.is_some()
            && matches!(selected, ScopeInsertion::Known(_))
            && self
                .entries
                .get(..next)
                .ok_or_else(invalid)?
                .contains(&Some(entry))
        {
            return Ok(ControlFlow::Continue(true));
        }
        if next == self.entries.len() {
            return Ok(ControlFlow::Continue(false));
        }

        let bytes = size_of::<Entry>()
            + usize::from(known_namespace.is_none()) * size_of::<NamespaceId>()
            + selected.additional_bytes();
        if grow_projection_checked(grant, bytes as u64)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let install = (|| {
            let entry_slot = self.entries.get_mut(next)?;
            let namespace_slot = self.namespaces.get_mut(namespace_index)?;
            self.scopes.install(&selected)?;
            if known_namespace.is_none() {
                *namespace_slot = Some(namespace_from_digest(namespace));
                self.namespace_count += 1;
            }
            *entry_slot = Some(entry);
            self.entry_count += 1;
            Some(())
        })();
        if install.is_none() {
            let released = grant.shrink(bytes as u64);
            debug_assert!(released);
            return Err(invalid());
        }
        Ok(ControlFlow::Continue(true))
    }
}
