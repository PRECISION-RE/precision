use crate::{MergeError, MergeSide};

/// Ancestor bytes and labelled actual parents for shared file dispatch.
pub(in crate::merge) struct MergeVersions<'a> {
    base: &'a [u8],
    first: (MergeSide, &'a [u8]),
    remaining: Vec<(MergeSide, &'a [u8])>,
}

impl<'a> MergeVersions<'a> {
    pub(super) fn binary(base: &'a [u8], ours: &'a [u8], theirs: &'a [u8]) -> Self {
        Self {
            base,
            first: (MergeSide::Ours, ours),
            remaining: vec![(MergeSide::Theirs, theirs)],
        }
    }

    pub(in crate::merge) fn parents(
        base: &'a [u8],
        first: &'a [u8],
        remaining: &[&'a [u8]],
    ) -> Self {
        Self {
            base,
            first: (MergeSide::Parent { index: 0 }, first),
            remaining: remaining
                .iter()
                .enumerate()
                .map(|(index, bytes)| (MergeSide::Parent { index: index + 1 }, *bytes))
                .collect(),
        }
    }

    pub(in crate::merge) const fn base(&self) -> &[u8] {
        self.base
    }

    pub(in crate::merge) fn read_parents<T>(
        &self,
        mut read: impl FnMut(MergeSide, &[u8]) -> Result<T, MergeError>,
    ) -> Result<(T, Vec<T>), MergeError> {
        let first = read(self.first.0, self.first.1)?;
        let remaining = self
            .remaining
            .iter()
            .map(|(side, bytes)| read(*side, bytes))
            .collect::<Result<_, _>>()?;
        Ok((first, remaining))
    }
}
