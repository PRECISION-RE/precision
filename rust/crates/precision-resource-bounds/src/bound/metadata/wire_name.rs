use crate::ResourceBound;
use precision_wire_model::WireText;
use std::ops::ControlFlow;
use strum::IntoEnumIterator;

impl ResourceBound {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::iter().find(|bound| bound.name() == name)
    }

    pub(crate) fn matches_wire_name(
        self,
        name: WireText<'_>,
    ) -> Result<ControlFlow<(), bool>, precision_wire_model::ProjectionError> {
        name.try_equals(self.name())
    }

    /// Matches decoded source text against the resource registry without ownership.
    /// A stopped source returns `ControlFlow::Break` without an absent result.
    ///
    /// # Errors
    /// Original text projection protocol failure.
    pub fn from_wire_name(
        name: WireText<'_>,
    ) -> Result<ControlFlow<(), Option<Self>>, precision_wire_model::ProjectionError> {
        if let WireText::Utf8(name) = name {
            if precision_wire_model::projection_checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            return Ok(ControlFlow::Continue(Self::from_name(name)));
        }
        Self::from_wire_name_with_context(name, None)
    }

    /// Matches decoded source text under the original source admission.
    ///
    /// # Errors
    /// Original source admission or text projection protocol failure.
    pub fn from_wire_name_in(
        name: WireText<'_>,
        context: &precision_wire_model::SourceContext<'_>,
    ) -> Result<ControlFlow<(), Option<Self>>, precision_wire_model::ProjectionError> {
        Self::from_wire_name_with_context(name, Some(context))
    }

    fn from_wire_name_with_context(
        name: WireText<'_>,
        context: Option<&precision_wire_model::SourceContext<'_>>,
    ) -> Result<ControlFlow<(), Option<Self>>, precision_wire_model::ProjectionError> {
        for bound in Self::iter() {
            let matched = match context {
                Some(context) => name.try_equals_in(bound.name(), context),
                None => bound.matches_wire_name(name),
            }?;
            let ControlFlow::Continue(matched) = matched else {
                return Ok(ControlFlow::Break(()));
            };
            if matched {
                return Ok(ControlFlow::Continue(Some(bound)));
            }
        }
        Ok(ControlFlow::Continue(None))
    }
}

#[cfg(test)]
mod tests {
    use super::ResourceBound;
    use precision_wire_model::WireText;
    use strum::IntoEnumIterator;

    #[test]
    fn resource_name_binding_uses_exact_registry_spelling_for_every_slot() {
        for bound in ResourceBound::iter() {
            let name = WireText::Utf8(bound.name());
            assert_eq!(
                bound.matches_wire_name(name).unwrap(),
                std::ops::ControlFlow::Continue(true)
            );
            assert_eq!(
                ResourceBound::from_wire_name(name).unwrap(),
                std::ops::ControlFlow::Continue(Some(bound))
            );
            for other in ResourceBound::iter().filter(|other| *other != bound) {
                assert_eq!(
                    other.matches_wire_name(name).unwrap(),
                    std::ops::ControlFlow::Continue(false)
                );
            }
        }
        for spelling in ["", "Pass-Memory", "pass-memory ", "unknown"] {
            let name = WireText::Utf8(spelling);
            assert_eq!(
                ResourceBound::from_wire_name(name).unwrap(),
                std::ops::ControlFlow::Continue(None)
            );
            assert!(
                ResourceBound::iter().all(|bound| bound.matches_wire_name(name).unwrap()
                    == std::ops::ControlFlow::Continue(false))
            );
        }
    }

    #[test]
    fn prior_typed_stop_does_not_become_an_unknown_resource() {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert_eq!(
                ResourceBound::from_wire_name(WireText::Utf8("pass_memory")).unwrap(),
                std::ops::ControlFlow::Break(())
            );
            Err::<(), _>(std::io::Error::other("original resource stop"))
        });
        let Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) = outcome else {
            panic!("original resource stop was not returned")
        };
        assert_eq!(error.to_string(), "original resource stop");
    }

    #[test]
    fn source_name_lookup_requires_the_original_admission() {
        let context = precision_wire_model::SourceContext::refusing();
        let name = WireText::Utf8(ResourceBound::PassMemory.name());
        assert!(matches!(
            ResourceBound::from_wire_name_in(name, &context),
            Err(precision_wire_model::ProjectionError::Scratch(_))
        ));
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(
                ResourceBound::from_wire_name_in(name, &context)
                    .unwrap()
                    .is_break()
            );
            Err::<(), _>(std::io::Error::other("original resource stop"))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) if error.to_string() == "original resource stop")
        );
    }

    #[test]
    fn source_name_lookup_releases_its_admission_and_keeps_a_sibling() {
        use precision_wire_model::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceContext};
        use std::cell::Cell;

        #[derive(Debug, Default)]
        struct Account(Cell<u64>);

        impl ScratchAccount for Account {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
                let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
                self.0
                    .set(self.0.get().checked_add(bytes).ok_or(ScratchRefusal)?);
                Ok(precision_wire_model::SourceScratchReceipt::raw())
            }

            fn release(&self, _: ReleaseToken, count: u64, size: u64) {
                self.0.set(self.0.get() - count * size);
            }

            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let account = Account::default();
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        for bound in ResourceBound::iter() {
            assert_eq!(
                ResourceBound::from_wire_name_in(WireText::Utf8(bound.name()), &context).unwrap(),
                std::ops::ControlFlow::Continue(Some(bound))
            );
            assert_eq!(account.0.get(), 1);
        }
        drop(sibling);
        assert_eq!(account.0.get(), 0);
    }
}
