use std::cell::RefCell;

use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::{BoundDeclarations, BoundRole, ResourceBound, ResourceBoundError};

use super::constants::VECTOR_CAPACITY_GROWTH_FACTOR;
use crate::LoadError;

/// Shared admission for owned image buffers and overlapping allocation requests.
#[derive(Debug)]
pub struct LoaderBudget<'a> {
    budget: RefCell<PassBudget<'a>>,
}

impl<'a> LoaderBudget<'a> {
    /// Whole-load allocation and decoded-structure admission used by this reader budget.
    #[must_use]
    pub fn resource_declarations() -> BoundDeclarations {
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::DeclaredStructureSize, BoundRole::Attestation);
        declarations
    }
    /// Shared allocation admission for one loading context.
    #[must_use]
    pub fn new(context: &'a PassContext) -> Self {
        Self {
            budget: RefCell::new(PassBudget::new(context)),
        }
    }

    /// Checks the caller's deadline.
    ///
    /// # Errors
    ///
    /// [`LoadError::Context`] when the deadline has elapsed.
    pub fn checkpoint(&self) -> Result<(), LoadError> {
        self.budget.borrow().checkpoint().map_err(load_stop)
    }

    /// Admits retained payload bytes against the cumulative memory bound.
    ///
    /// # Errors
    ///
    /// [`LoadError::Bound`] for overflow or exhausted memory, or [`LoadError::Context`] for the deadline.
    pub fn charge_payload(&self, length: usize) -> Result<(), LoadError> {
        self.budget
            .borrow_mut()
            .charge_payload(length)
            .map_err(load_stop)
    }

    /// Admits capacity and overlapping buffers before a fallible exact reserve.
    ///
    /// # Errors
    ///
    /// [`LoadError`] for count, memory, deadline or allocation refusal.
    pub fn reserve<T>(&self, vector: &mut Vec<T>, additional: usize) -> Result<(), LoadError> {
        self.checkpoint()?;
        let bounds = self.budget.borrow().context().resources();
        let requested = bounds.checked_total(
            ResourceBound::EntryCount,
            vector.len() as u64,
            additional as u64,
        )?;
        let requested = self.checked_usize(ResourceBound::EntryCount, requested)?;
        if requested <= vector.capacity() {
            return Ok(());
        }
        let doubled = self.checked_product(
            ResourceBound::EntryCount,
            vector.capacity(),
            VECTOR_CAPACITY_GROWTH_FACTOR,
        )?;
        let capacity = requested.max(doubled);
        let bytes = self.checked_product(ResourceBound::PassMemory, capacity, size_of::<T>())?;
        self.budget
            .borrow()
            .check_payload(bytes)
            .map_err(load_stop)?;
        let retained = (capacity - vector.capacity()) * size_of::<T>();
        self.charge_payload(retained)?;
        vector.try_reserve_exact(capacity - vector.len())?;
        Ok(())
    }

    fn checked_product(
        &self,
        bound: ResourceBound,
        multiplicand: usize,
        multiplier: usize,
    ) -> Result<usize, LoadError> {
        multiplicand.checked_mul(multiplier).ok_or_else(|| {
            self.budget
                .borrow()
                .context()
                .resources()
                .resource_refusal(ResourceBoundError::MultiplicationOverflow {
                    bound,
                    multiplicand: multiplicand as u64,
                    multiplier: multiplier as u64,
                    maximum: usize::MAX as u64,
                })
                .into()
        })
    }

    fn checked_usize(&self, bound: ResourceBound, value: u64) -> Result<usize, LoadError> {
        usize::try_from(value).map_err(|_| {
            self.budget
                .borrow()
                .context()
                .resources()
                .resource_refusal(ResourceBoundError::RepresentationOverflow {
                    bound,
                    value,
                    maximum: usize::MAX as u64,
                })
                .into()
        })
    }

    /// Adds one value after admitting vector growth.
    ///
    /// # Errors
    ///
    /// The errors of [`Self::reserve`].
    pub fn push<T>(&self, vector: &mut Vec<T>, value: T) -> Result<(), LoadError> {
        self.reserve(vector, 1)?;
        vector.push(value);
        Ok(())
    }

    /// Admits exact decoded bytes before allocating lossy text.
    ///
    /// # Errors
    ///
    /// [`LoadError`] for raw or decoded name size, cumulative memory, deadline or allocation refusal.
    pub fn text(&self, bytes: &[u8]) -> Result<String, LoadError> {
        self.join_text(&[bytes])
    }

    /// Concatenates admitted lossy text parts under one name-size and memory budget.
    ///
    /// # Errors
    ///
    /// [`LoadError`] for name size, cumulative memory, deadline or allocation refusal.
    pub fn join_text(&self, parts: &[&[u8]]) -> Result<String, LoadError> {
        let bounds = self.budget.borrow().context().resources();
        let mut length = 0;
        for part in parts {
            length = bounds.checked_total(
                ResourceBound::DeclaredStructureSize,
                length,
                self.text_length(part)? as u64,
            )?;
        }
        let length = self.checked_usize(ResourceBound::PassMemory, length)?;
        self.charge_payload(length)?;
        let mut text = String::new();
        text.try_reserve_exact(length)?;
        for bytes in parts {
            for chunk in bytes.utf8_chunks() {
                self.checkpoint()?;
                text.push_str(chunk.valid());
                if !chunk.invalid().is_empty() {
                    text.push(char::REPLACEMENT_CHARACTER);
                }
            }
        }
        Ok(text)
    }

    /// Exact lossy UTF-8 length after raw and decoded name-size admission.
    ///
    /// # Errors
    ///
    /// [`LoadError::Bound`] for name-size overflow or refusal, or [`LoadError::Context`] for the deadline.
    pub fn text_length(&self, bytes: &[u8]) -> Result<usize, LoadError> {
        let bounds = self.budget.borrow().context().resources();
        bounds.check(ResourceBound::DeclaredStructureSize, bytes.len() as u64)?;
        let mut length = 0;
        for chunk in bytes.utf8_chunks() {
            self.checkpoint()?;
            length = bounds.checked_total(
                ResourceBound::DeclaredStructureSize,
                length,
                chunk.valid().len() as u64,
            )?;
            if !chunk.invalid().is_empty() {
                length = bounds.checked_total(
                    ResourceBound::DeclaredStructureSize,
                    length,
                    char::REPLACEMENT_CHARACTER.len_utf8() as u64,
                )?;
            }
        }
        self.checked_usize(ResourceBound::PassMemory, length)
    }
}

fn load_stop(stop: PassStop) -> LoadError {
    match stop {
        PassStop::Bound(bound) => LoadError::Bound(bound),
        other => LoadError::Context(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::loading_context;
    use precision_resource_bounds::{ResourceBoundError, ResourceBounds};

    #[test]
    fn allocation_multiplication_overflow_names_the_product_and_refuses_the_run() {
        let context = loading_context(
            ResourceBounds::builder()
                .entry_count(u64::MAX)
                .pass_memory_bytes(u64::MAX)
                .build(),
        );
        let budget = LoaderBudget::new(&context);
        let mut values = Vec::<[u8; 2]>::new();
        let requested = usize::MAX / size_of::<[u8; 2]>() + 1;
        let error = budget.reserve(&mut values, requested).unwrap_err();
        let LoadError::Bound(cause) = error else {
            panic!("expected typed allocation accounting refusal");
        };
        assert_eq!(values.capacity(), 0);
        assert_eq!(
            context.resources().validate_publication(),
            Err(precision_resource_bounds::ResourceRunError::Resource(cause)),
        );
        assert_eq!(
            cause.to_string(),
            format!(
                "resource accounting for pass-memory overflowed: {requested} times {} exceeds {}",
                size_of::<[u8; 2]>(),
                usize::MAX,
            ),
        );
    }

    #[test]
    fn exact_text_admission_is_cumulative_and_lossy_conversion_is_bounded() {
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(7)
            .declared_structure_size_bytes(4)
            .build();
        let context = loading_context(bounds);
        let budget = LoaderBudget::new(&context);
        assert_eq!(budget.text_length(&[0xff]).unwrap(), 3);
        assert_eq!(budget.text(&[0xff]).unwrap(), "\u{fffd}");
        assert_eq!(budget.join_text(&[b"ab", b"cd"]).unwrap(), "abcd");
        assert!(matches!(
            budget.charge_payload(1),
            Err(LoadError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 7,
                attempted: 8
            }))
        ));
        assert!(matches!(
            budget.text_length(&[0xff, 0xff]),
            Err(LoadError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::DeclaredStructureSize,
                ..
            }))
        ));
    }

    #[test]
    fn overlapping_vector_reserves_are_admitted_before_mutation() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(11).build();
        let context = loading_context(bounds);
        let budget = LoaderBudget::new(&context);
        let mut values = Vec::<u32>::new();
        budget.reserve(&mut values, 1).unwrap();
        values.push(7);
        let capacity = values.capacity();
        assert!(matches!(
            budget.reserve(&mut values, 1),
            Err(LoadError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                ..
            }))
        ));
        assert_eq!(values.capacity(), capacity);
        assert_eq!(values, [7]);
        let bounds = ResourceBounds::builder().pass_memory_bytes(1024).build();
        let context = loading_context(bounds);
        let budget = LoaderBudget::new(&context);
        assert!(budget.push(&mut Vec::new(), 7_u32).is_ok());
        assert!(matches!(
            load_stop(PassStop::DeadlineReached),
            LoadError::Context(PassStop::DeadlineReached)
        ));
    }
}
