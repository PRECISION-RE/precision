use super::CanonicalSequenceError;

/// Pairwise canonical order of one streamed sequence.
///
/// Each admitted element is related to the element before it, so the order keeps one element of
/// state.
/// Admission never stops at a violation: element validation completes first, and
/// [`CanonicalSequence::finish`] reports the first violation.
#[derive(Debug)]
pub struct CanonicalSequence<Element> {
    previous: Option<Element>,
    admitted: usize,
    first_violation: Option<usize>,
}

impl<Element> CanonicalSequence<Element> {
    /// Creates a sequence with no admitted element.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            previous: None,
            admitted: 0,
            first_violation: None,
        }
    }

    /// Admits `next` when `in_order(previous, next)` holds for the element before it.
    ///
    /// The first element has no predecessor and is never a violation.
    pub fn admit_related(
        &mut self,
        next: Element,
        in_order: impl FnOnce(&Element, &Element) -> bool,
    ) {
        let position = self.admitted;
        self.admitted += 1;
        if let Some(previous) = &self.previous
            && !in_order(previous, &next)
            && self.first_violation.is_none()
        {
            self.first_violation = Some(position);
        }
        self.previous = Some(next);
    }

    /// Reports the first element that was not in order.
    ///
    /// # Errors
    /// [`CanonicalSequenceError::NotCanonical`] at the first violating position.
    pub fn finish(self) -> Result<(), CanonicalSequenceError> {
        self.check()
    }

    /// Reports the first violation while retaining the last element.
    ///
    /// # Errors
    /// [`CanonicalSequenceError::NotCanonical`] at the first violating position.
    pub fn check(&self) -> Result<(), CanonicalSequenceError> {
        match self.first_violation {
            Some(position) => Err(CanonicalSequenceError::NotCanonical { position }),
            None => Ok(()),
        }
    }
}

impl<Element> Default for CanonicalSequence<Element> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Element: Ord> CanonicalSequence<Element> {
    /// Admits `next` when it is strictly greater than the element before it.
    pub fn admit(&mut self, next: Element) {
        self.admit_related(next, |previous, next| previous < next);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::{CanonicalSequence, CanonicalSequenceError};

    #[test]
    fn checking_a_violation_keeps_the_last_element_until_release() {
        struct Element<'a>(&'a Cell<usize>);
        impl Drop for Element<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }

        let drops = Cell::new(0);
        let mut sequence = CanonicalSequence::new();
        sequence.admit_related(Element(&drops), |_, _| true);
        sequence.admit_related(Element(&drops), |_, _| false);
        assert_eq!(drops.get(), 1);
        assert!(matches!(
            sequence.check(),
            Err(CanonicalSequenceError::NotCanonical { position: 1 })
        ));
        assert_eq!(drops.get(), 1);
        drop(sequence);
        assert_eq!(drops.get(), 2);
    }
}
