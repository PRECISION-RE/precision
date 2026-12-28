use super::checked_type_error::CheckedTypeError;

/// Ordered fixed-size type graph identities with admitted backing.
pub(super) struct CheckedTypeSet<T, G> {
    entries: Vec<T>,
    backing: Option<G>,
}

impl<T: Copy + Ord, G> CheckedTypeSet<T, G> {
    pub(super) fn new() -> Self {
        Self {
            entries: Vec::new(),
            backing: None,
        }
    }

    pub(super) fn insert<E: std::error::Error + 'static>(
        &mut self,
        value: T,
        admit: &mut impl FnMut(usize, usize) -> Result<G, E>,
        increment: &mut impl FnMut(usize) -> Result<usize, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<bool, CheckedTypeError<E>> {
        let mut low = 0;
        let mut remaining = self.entries.as_slice();
        while !remaining.is_empty() {
            checkpoint().map_err(CheckedTypeError::Stopped)?;
            let (before, from) = remaining.split_at(remaining.len() / 2);
            let Some((entry, after)) = from.split_first() else {
                break;
            };
            match entry.cmp(&value) {
                std::cmp::Ordering::Less => {
                    low += before.len() + 1;
                    remaining = after;
                }
                std::cmp::Ordering::Greater => remaining = before,
                std::cmp::Ordering::Equal => return Ok(false),
            }
        }
        if self.entries.len() == self.entries.capacity() {
            let count = increment(self.entries.len()).map_err(CheckedTypeError::Stopped)?;
            if self.entries.len().checked_add(1) != Some(count) {
                return Err(CheckedTypeError::InvalidIncrement {
                    current: self.entries.len(),
                    returned: count,
                });
            }
            let scratch = admit(1, size_of::<Vec<T>>() + size_of::<[G; 2]>())
                .map_err(CheckedTypeError::Stopped)?;
            let backing = admit(count, size_of::<T>()).map_err(CheckedTypeError::Stopped)?;
            let mut replacement = Vec::new();
            replacement
                .try_reserve_exact(count)
                .map_err(CheckedTypeError::Allocation)?;
            for existing in &self.entries {
                checkpoint().map_err(CheckedTypeError::Stopped)?;
                replacement.push(*existing);
            }
            self.entries = replacement;
            self.backing = Some(backing);
            drop(scratch);
        }
        self.entries.push(value);
        for index in (low..self.entries.len() - 1).rev() {
            checkpoint().map_err(CheckedTypeError::Stopped)?;
            self.entries.swap(index, index + 1);
        }
        Ok(true)
    }

    pub(super) fn into_parts(self) -> (Vec<T>, Option<G>) {
        (self.entries, self.backing)
    }
}
