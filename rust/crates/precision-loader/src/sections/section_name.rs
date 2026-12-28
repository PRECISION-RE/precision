use std::fmt;

use crate::{LoadError, LoaderBudget};

/// Name of a section as the image spells it, without the padding that fills the name field.
///
/// A byte that is not valid UTF-8 is replaced by the replacement character, so a name is always displayable.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SectionName(String);

impl SectionName {
    /// The name spelled by `field`, read up to its first zero byte.
    ///
    /// # Errors
    ///
    /// [`LoadError`] for raw or decoded name size, shared memory, deadline or allocation refusal.
    pub fn from_field(field: &[u8], budget: &LoaderBudget<'_>) -> Result<Self, LoadError> {
        let end = field
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(field.len());
        let spelled = field.get(..end).unwrap_or_default();
        budget.text(spelled).map(Self)
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SectionName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use precision_pass_host::PassStop;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    use super::SectionName;
    use crate::testing::loading_context;
    use crate::{LoadError, LoaderBudget};

    fn name(field: &[u8]) -> SectionName {
        let bounds = ResourceBounds::default();
        let context = loading_context(bounds);
        SectionName::from_field(field, &LoaderBudget::new(&context)).unwrap()
    }

    #[test]
    fn the_name_ends_at_the_first_zero_byte() {
        assert_eq!(name(b".text\0\0\0").as_str(), ".text");
    }

    #[test]
    fn a_name_filling_the_whole_field_is_kept_whole() {
        assert_eq!(name(b".textabc").as_str(), ".textabc");
    }

    #[test]
    fn bytes_that_are_not_utf8_are_replaced() {
        assert_eq!(name(b"a\xffb\0").as_str(), "a\u{fffd}b");
    }

    #[test]
    fn an_empty_field_gives_an_empty_name() {
        assert_eq!(name(b"").as_str(), "");
    }

    #[test]
    fn raw_and_decoded_prefixes_obey_zero_exact_and_one_over_limits() {
        for (field, limit, expected) in [
            (&b"\0ignored"[..], 0, ""),
            (&b".text\0ignored"[..], 5, ".text"),
            (&b"a\xffb\0ignored"[..], 5, "a\u{fffd}b"),
        ] {
            let bounds = ResourceBounds::builder()
                .declared_structure_size_bytes(limit)
                .build();
            let context = loading_context(bounds);
            assert_eq!(
                SectionName::from_field(field, &LoaderBudget::new(&context))
                    .unwrap()
                    .as_str(),
                expected
            );
        }
        for (field, limit, attempted) in [
            (&b"x\0"[..], 0, 1),
            (&b".text"[..], 4, 5),
            (&b"a\xffb"[..], 4, 5),
        ] {
            let bounds = ResourceBounds::builder()
                .declared_structure_size_bytes(limit)
                .build();
            let context = loading_context(bounds);
            let error = SectionName::from_field(field, &LoaderBudget::new(&context)).unwrap_err();
            assert!(matches!(
                error,
                LoadError::Bound(ResourceBoundError::LimitReached {
                    bound: ResourceBound::DeclaredStructureSize,
                    limit: actual_limit,
                    attempted: actual_attempted,
                }) if actual_limit == limit && actual_attempted == attempted
            ));
        }
    }

    #[test]
    fn multiple_names_share_one_retained_payload_admission() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(5).build();
        let context = loading_context(bounds);
        let budget = LoaderBudget::new(&context);
        let first = SectionName::from_field(b"ab\0tail", &budget).unwrap();
        let second = SectionName::from_field(b"\xff\0tail", &budget).unwrap();
        assert_eq!(first.as_str(), "ab");
        assert_eq!(second.as_str(), "\u{fffd}");
        let error = SectionName::from_field(b"c", &budget).unwrap_err();
        assert!(matches!(
            error,
            LoadError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 5,
                attempted: 6,
            })
        ));
    }

    #[test]
    fn expired_context_refuses_empty_and_nonempty_section_names() {
        let context = loading_context(ResourceBounds::builder().pass_time_budget_ms(0).build());
        let budget = LoaderBudget::new(&context);
        for field in [&b""[..], &b"\0ignored"[..], &b".text"[..], &b"\xff"[..]] {
            assert!(matches!(
                SectionName::from_field(field, &budget),
                Err(LoadError::Context(PassStop::DeadlineReached))
            ));
        }
    }
}
