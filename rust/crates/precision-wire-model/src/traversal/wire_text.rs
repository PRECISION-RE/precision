use super::WireCharacters;

/// Borrowed UTF-8 or replayable decoded character storage.
#[derive(Debug, Clone, Copy)]
pub enum WireText<'a> {
    /// Complete decoded UTF-8 text.
    Utf8(&'a str),
    /// Complete decoded character source with an exact UTF-8 length.
    Characters(&'a dyn WireCharacters),
}

/// Bytes of a comparison that reads both texts character by character on an account that admits it.
fn fallback_comparison_bytes() -> Result<u64, super::ProjectionError> {
    use std::ops::ControlFlow;

    let guard = size_of::<Option<crate::ScratchGrant<'_>>>().max(size_of::<
        Result<crate::ScratchGrant<'_>, crate::ScratchRefusal>,
    >());
    let checkpoint = size_of::<Result<ControlFlow<()>, super::ProjectionError>>();
    let verdict = size_of::<super::Projection>().max(size_of::<ControlFlow<(), bool>>());
    let reply = size_of::<
        Result<super::Projection, super::ProjectionVisitError<std::convert::Infallible>>,
    >()
    .max(size_of::<
        Result<ControlFlow<(), bool>, super::ProjectionError>,
    >())
    .max(checkpoint + verdict);
    crate::checked_workspace_size(
        0,
        &[
            size_of::<std::str::Chars<'_>>(),
            size_of::<bool>(),
            size_of::<(&mut std::str::Chars<'_>, &mut bool)>(),
            guard,
            reply,
        ],
    )
}

impl WireText<'_> {
    /// Visits decoded scalars until the callback's first stop.
    pub fn visit_characters(
        self,
        visitor: &mut super::CharacterVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        match self {
            Self::Utf8(text) => {
                for character in text.chars() {
                    visitor(character)?;
                }
                std::ops::ControlFlow::Continue(())
            }
            Self::Characters(text) => text.visit_characters(visitor),
        }
    }

    /// Exact decoded UTF-8 byte length.
    #[must_use]
    pub fn utf8_len(self) -> usize {
        match self {
            Self::Utf8(text) => text.len(),
            Self::Characters(text) => text.utf8_len(),
        }
    }

    /// Compares decoded scalars while preserving typed protocol failures and stops.
    ///
    /// # Errors
    /// Original producer protocol refusal.
    pub fn try_equals(
        self,
        expected: &str,
    ) -> Result<std::ops::ControlFlow<(), bool>, super::ProjectionError> {
        self.try_equals_with_context(expected, None)
    }

    /// Compares decoded scalars under the source's retained-state admission.
    ///
    /// # Errors
    /// Original source admission or producer protocol refusal.
    pub fn try_equals_in(
        self,
        expected: &str,
        context: &crate::SourceContext<'_>,
    ) -> Result<std::ops::ControlFlow<(), bool>, super::ProjectionError> {
        self.try_equals_with_context(expected, Some(context))
    }

    pub(crate) fn try_equals_with_context(
        self,
        expected: &str,
        context: Option<&crate::SourceContext<'_>>,
    ) -> Result<std::ops::ControlFlow<(), bool>, super::ProjectionError> {
        self.compare_in_context(expected, context, false)
    }

    pub(crate) fn compare_in_context(
        self,
        expected: &str,
        context: Option<&crate::SourceContext<'_>>,
        admitted_comparison: bool,
    ) -> Result<std::ops::ControlFlow<(), bool>, super::ProjectionError> {
        use std::ops::ControlFlow;
        if super::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let length = self.utf8_len();
        if super::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if length != expected.len() {
            return Ok(ControlFlow::Continue(false));
        }
        if let Some(context) = context {
            match context.local_source_checkpoint()? {
                Some(ControlFlow::Continue(())) => {
                    if admitted_comparison && let Self::Utf8(text) = self {
                        return super::visitation_protocol::compare_admitted_utf8(
                            context, text, expected,
                        );
                    }
                    return super::visitation_protocol::compare_local_text(
                        context,
                        self,
                        expected,
                        admitted_comparison,
                    );
                }
                Some(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                None => {}
            }
        }
        let fallback = if let Some(context) = context {
            use crate::traversal::root_scope::record_fault;
            let bytes = fallback_comparison_bytes().map_err(record_fault)?;
            let admitted = context.reserve(1, bytes);
            if super::projection_checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            Some(admitted.map_err(|source| record_fault(source.into()))?)
        } else {
            None
        };
        let mut remaining = expected.chars();
        let mut equal = true;
        let mut consume = |character| {
            if remaining.next() == Some(character) {
                Ok::<_, std::convert::Infallible>(ControlFlow::Continue(()))
            } else {
                equal = false;
                Ok(ControlFlow::Break(()))
            }
        };
        let outcome = match context {
            Some(context) => super::visitation_protocol::visit_text_in_frame::<false, _, _>(
                context,
                self,
                &mut consume,
            ),
            None => {
                super::checked_visitation::try_visit_text_with_context(None, self, &mut consume)
            }
        };
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(super::ProjectionVisitError::Projection { source }) => return Err(source),
            Err(super::ProjectionVisitError::Visitor { source }) => match source {},
        };
        if super::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let compared = if !equal {
            ControlFlow::Continue(false)
        } else if outcome == super::Projection::Stopped {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(remaining.next().is_none())
        };
        drop(fallback);
        if super::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(compared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ops::ControlFlow;

    #[derive(Debug)]
    struct InterruptedText;

    impl WireCharacters for InterruptedText {
        fn utf8_len(&self) -> usize {
            2
        }

        fn visit_characters(
            &self,
            visitor: &mut super::super::CharacterVisitor<'_>,
        ) -> ControlFlow<()> {
            visitor('a')?;
            ControlFlow::Break(())
        }
    }

    #[test]
    fn comparison_distinguishes_an_interrupted_producer_from_a_mismatch() {
        let text = WireText::Characters(&InterruptedText);
        assert!(matches!(
            text.try_equals("ab"),
            Err(crate::ProjectionError::ProducerStopped)
        ));
        assert_eq!(text.try_equals("xb").unwrap(), ControlFlow::Continue(false));
        assert_eq!(
            WireText::Utf8("ab").try_equals("ab").unwrap(),
            ControlFlow::Continue(true)
        );
    }

    #[test]
    fn comparison_preserves_a_prior_typed_stop_before_length_or_characters() {
        use crate::source::test_support::LimitedScratchAccount;
        #[derive(Debug)]
        struct Unvisited;
        impl WireCharacters for Unvisited {
            fn utf8_len(&self) -> usize {
                panic!("length after typed stop")
            }
            fn visit_characters(
                &self,
                _: &mut super::super::CharacterVisitor<'_>,
            ) -> ControlFlow<()> {
                panic!("characters after typed stop")
            }
        }
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = crate::SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(
                WireText::Characters(&Unvisited)
                    .try_equals_in("ab", &context)
                    .unwrap()
                    .is_break()
            );
            assert_eq!(account.retained(), 1);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn comparison_rejects_a_producer_that_ignores_a_mismatch_stop() {
        #[derive(Debug)]
        struct IgnoredStop;
        impl WireCharacters for IgnoredStop {
            fn utf8_len(&self) -> usize {
                2
            }
            fn visit_characters(
                &self,
                visitor: &mut super::super::CharacterVisitor<'_>,
            ) -> ControlFlow<()> {
                let _ = visitor('a');
                let _ = visitor('b');
                ControlFlow::Continue(())
            }
        }
        assert!(matches!(
            WireText::Characters(&IgnoredStop).try_equals("xb"),
            Err(crate::ProjectionError::ContinueAfterStop)
        ));
    }

    #[test]
    fn comparison_propagates_a_typed_stop_during_character_replay() {
        #[derive(Debug)]
        struct StoppingText<'scope>(&'scope crate::TypedFailureCapture);
        impl WireCharacters for StoppingText<'_> {
            fn utf8_len(&self) -> usize {
                2
            }
            fn visit_characters(
                &self,
                visitor: &mut super::super::CharacterVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor('a')?;
                assert_eq!(self.0.capture(), Ok(true));
                visitor('b')
            }
        }
        let account = crate::source::test_support::LimitedScratchAccount::new(u64::MAX);
        let context = crate::SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert!(
                WireText::Characters(&StoppingText(capture))
                    .try_equals_in("ab", &context)
                    .unwrap()
                    .is_break()
            );
            assert_eq!(account.retained(), 1);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn comparison_admits_visitation_with_live_sibling_storage() {
        use crate::source::test_support::LimitedScratchAccount;
        use std::cell::Cell;

        #[derive(Debug)]
        struct ObservedText<'a>(&'a Cell<bool>);
        impl WireCharacters for ObservedText<'_> {
            fn utf8_len(&self) -> usize {
                1
            }
            fn visit_characters(
                &self,
                visitor: &mut super::super::CharacterVisitor<'_>,
            ) -> ControlFlow<()> {
                self.0.set(true);
                visitor('a')
            }
        }

        let visited = Cell::new(false);
        let account = LimitedScratchAccount::new(1);
        let context = crate::SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let outcome = WireText::Characters(&ObservedText(&visited)).try_equals_in("a", &context);
        assert!(matches!(outcome, Err(crate::ProjectionError::Scratch(_))));
        assert!(!visited.get());
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);

        let account = LimitedScratchAccount::new(u64::MAX);
        let context = crate::SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        assert_eq!(
            WireText::Characters(&ObservedText(&visited))
                .try_equals_in("a", &context)
                .unwrap(),
            ControlFlow::Continue(true)
        );
        assert!(visited.get());
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}
