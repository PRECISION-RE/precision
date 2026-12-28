use super::constants::{SHA256_DIGEST_BYTES, SHA256_HEX_CHARS};
use super::{InputIdentity, InputIdentityParseError, InputIdentitySourceError};
use precision_wire_model::{
    ModelVisitor, Projection, SourceConstruction, SourceModel, SourceNode, SourceShape,
    SourceShapeError, WireText,
};
use std::ops::ControlFlow;

impl InputIdentity {
    /// Parses decoded identity text through the original scalar predicates.
    /// A stopped source returns `ControlFlow::Break` without an identity.
    ///
    /// # Errors
    /// Original identity refusal or distinct decoded-character producer failure.
    pub fn parse_source_text(
        text: WireText<'_>,
    ) -> Result<ControlFlow<(), Self>, InputIdentitySourceError> {
        Self::parse_source_text_with_context(text, None, None)
    }

    /// Parses identity text under the original source account.
    ///
    /// # Errors
    /// Original source admission, identity or character producer refusal.
    pub fn parse_source_text_in(
        text: WireText<'_>,
        context: &precision_wire_model::SourceContext<'_>,
    ) -> Result<ControlFlow<(), Self>, InputIdentitySourceError> {
        Self::parse_source_text_with_context(text, Some(context), None)
    }

    fn parse_source_text_with_context(
        text: WireText<'_>,
        context: Option<&precision_wire_model::SourceContext<'_>>,
        model: Option<&precision_wire_model::ModelOperation<'_, '_, '_, InputIdentitySourceError>>,
    ) -> Result<ControlFlow<(), Self>, InputIdentitySourceError> {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let operation = |capture: &precision_wire_model::TypedFailureCapture| {
            Self::parse_source_text_captured(text, context, capture)
        };
        // TODO: Select the original admission refusal before retiring its attempt state.
        let _scope = context
            .map(|context| {
                context.reserve(
                    1,
                    (size_of::<precision_wire_model::TypedFailureCapture>()
                        + size_of::<Result<ControlFlow<(), Self>, InputIdentitySourceError>>()
                        + size_of::<
                            Result<
                                ControlFlow<(), Self>,
                                precision_wire_model::TypedFailureBoundaryError<
                                    InputIdentitySourceError,
                                >,
                            >,
                        >()
                        + size_of_val(&operation)
                        + size_of::<Option<precision_wire_model::ScratchGrant<'_>>>())
                        as u64,
                )
            })
            .transpose()?;
        let outcome =
            precision_wire_model::with_typed_failure_scope(operation).map_err(
                |error| match error {
                    precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
                    precision_wire_model::TypedFailureBoundaryError::Unreported => {
                        InputIdentitySourceError::UnreportedTypedFailure
                    }
                },
            );
        // TODO: Admit the reporter and select inner parser failures before each local grant release.
        match (model, outcome) {
            (Some(model), Err(source)) => model.fail(source).map(|_| ControlFlow::Break(())),
            (_, outcome) => outcome,
        }
    }

    fn parse_source_text_captured(
        text: WireText<'_>,
        context: Option<&precision_wire_model::SourceContext<'_>>,
        capture: &precision_wire_model::TypedFailureCapture,
    ) -> Result<ControlFlow<(), Self>, InputIdentitySourceError> {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let announced = text.utf8_len();
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if announced != SHA256_HEX_CHARS {
            return Err(InputIdentityParseError::WrongLength {
                expected: SHA256_HEX_CHARS,
                actual: announced,
            }
            .into());
        }
        // The character continuation borrows the decoder within its source
        // reservation. Both finish before the parsed identity is delivered.
        let reply = size_of::<Result<&[u8], base16ct::Error>>()
            .max(size_of::<Result<bool, precision_wire_model::ProjectionError>>());
        let decoding = size_of::<IdentityDecoder<'_>>()
            + size_of::<(usize, char)>()
            + size_of::<&mut IdentityDecoder<'_>>()
            + reply;
        let complete = size_of::<Result<ControlFlow<(), Self>, InputIdentitySourceError>>();
        let bytes = (decoding.max(complete)
            + size_of::<Option<precision_wire_model::ScratchGrant<'_>>>())
            as u64;
        let _state = context
            .map(|context| context.reserve(1, bytes))
            .transpose()?;
        let mut decoder = IdentityDecoder {
            capture,
            digest: [0; SHA256_DIGEST_BYTES],
            pair: [0; 2],
            used: 0,
            failure: None,
            stopped: false,
            malformed: false,
        };
        let mut consume = |character| decoder.consume(character);
        let produced = match context {
            Some(context) => {
                match precision_wire_model::try_visit_text_in(context, text, &mut |character| {
                    Ok::<_, std::convert::Infallible>(consume(character))
                }) {
                    Ok(projection) => ControlFlow::from(projection),
                    Err(precision_wire_model::ProjectionVisitError::Projection { source }) => {
                        return Err(source.into());
                    }
                    Err(precision_wire_model::ProjectionVisitError::Visitor { source }) => {
                        match source {}
                    }
                }
            }
            None => text.visit_characters(&mut consume),
        };
        drop(consume);
        let IdentityDecoder {
            digest,
            used,
            failure,
            malformed,
            ..
        } = decoder;
        if let Some(error) = failure {
            return Err(error);
        }
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if produced.is_break() {
            return Err(InputIdentitySourceError::ProducerStopped);
        }
        if used != announced {
            return Err(InputIdentitySourceError::DecodedLengthIncomplete {
                announced,
                actual: used,
            });
        }
        if malformed {
            return Err(InputIdentityParseError::NotLowercaseHexadecimal.into());
        }
        Ok(ControlFlow::Continue(Self::from_digest(digest)))
    }
}

struct IdentityDecoder<'scope> {
    capture: &'scope precision_wire_model::TypedFailureCapture,
    digest: [u8; SHA256_DIGEST_BYTES],
    pair: [u8; 2],
    used: usize,
    failure: Option<InputIdentitySourceError>,
    stopped: bool,
    malformed: bool,
}

impl IdentityDecoder<'_> {
    fn consume(&mut self, character: char) -> ControlFlow<()> {
        if self.stopped {
            return ControlFlow::Break(());
        }
        let end = self.used + character.len_utf8();
        if end > SHA256_HEX_CHARS {
            self.stopped = true;
            self.failure = match self.capture.capture() {
                Ok(true) => Some(InputIdentitySourceError::DecodedLengthExceeded {
                    announced: SHA256_HEX_CHARS,
                    attempted: end,
                }),
                Ok(false) => None,
                Err(source) => Some(source.into()),
            };
            return ControlFlow::Break(());
        }
        if !character.is_ascii() {
            self.malformed = true;
        } else if self.used.is_multiple_of(2) {
            self.pair[0] = character as u8;
        } else {
            self.pair[1] = character as u8;
            match self.digest.get_mut(self.used / 2) {
                Some(slot) => {
                    let byte = std::slice::from_mut(slot);
                    self.malformed |= base16ct::lower::decode(self.pair, byte).is_err();
                }
                None => self.malformed = true,
            }
        }
        self.used = end;
        ControlFlow::Continue(())
    }
}

impl SourceModel for InputIdentity {
    type Error = InputIdentitySourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(identity) =
            <Self as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        let outcome = visitor(&identity);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        Ok(outcome.into())
    }
}

impl SourceConstruction for InputIdentity {
    type Value = Self;

    fn construct_direct(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let SourceNode::Text(text) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Text,
                found: source.shape(),
            }
            .into());
        };
        Self::parse_source_text_with_context(text, Some(operation.context()), Some(operation))
    }
}

impl precision_wire_model::BufferedSourceModel for InputIdentity {
    type Error = InputIdentitySourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, InputIdentitySourceError>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <Self as SourceModel>::with_source(operation, source.node(), visitor)
    }
}

impl precision_wire_model::BufferedSourceConstruction for InputIdentity {
    type Value = Self;

    fn construct_buffered(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, InputIdentitySourceError>,
        source: precision_wire_model::BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, InputIdentitySourceError> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn malformed_hex_is_reported_after_the_original_character_producer_finishes() {
        #[derive(Debug)]
        struct Interrupted;
        impl precision_wire_model::WireCharacters for Interrupted {
            fn utf8_len(&self) -> usize {
                SHA256_HEX_CHARS
            }
            fn visit_characters(
                &self,
                visitor: &mut precision_wire_model::CharacterVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor('G')?;
                ControlFlow::Break(())
            }
        }
        assert!(matches!(
            InputIdentity::parse_source_text(WireText::Characters(&Interrupted)),
            Err(InputIdentitySourceError::ProducerStopped)
        ));
        for malformed in [
            format!("{}G", "a".repeat(63)),
            format!("{}é", "a".repeat(62)),
        ] {
            let expected = malformed.parse::<InputIdentity>().unwrap_err();
            assert_eq!(expected, InputIdentityParseError::NotLowercaseHexadecimal);
            assert!(matches!(
                InputIdentity::parse_source_text(WireText::Utf8(&malformed)),
                Err(InputIdentitySourceError::Parse(error)) if error == expected
            ));
        }
    }

    #[derive(Debug)]
    struct Account {
        limit: u64,
        retained: Cell<u64>,
    }

    impl precision_wire_model::ScratchAccount for Account {
        fn reserve(
            &self,
            count: u64,
            element_size: u64,
        ) -> Result<precision_wire_model::SourceScratchReceipt, precision_wire_model::ScratchRefusal>
        {
            let bytes = count
                .checked_mul(element_size)
                .ok_or(precision_wire_model::ScratchRefusal)?;
            let total = self
                .retained
                .get()
                .checked_add(bytes)
                .ok_or(precision_wire_model::ScratchRefusal)?;
            if total > self.limit {
                return Err(precision_wire_model::ScratchRefusal);
            }
            self.retained.set(total);
            Ok(precision_wire_model::SourceScratchReceipt::raw())
        }

        fn release(&self, _: precision_wire_model::ReleaseToken, count: u64, element_size: u64) {
            self.retained
                .set(self.retained.get() - count * element_size);
        }

        fn admit_entries(&self, _: u64) -> Result<(), precision_wire_model::ScratchRefusal> {
            Ok(())
        }
    }

    #[derive(Debug)]
    struct ObservedText<'a> {
        spelling: &'a str,
        visited: &'a Cell<bool>,
    }

    impl precision_wire_model::WireCharacters for ObservedText<'_> {
        fn utf8_len(&self) -> usize {
            self.spelling.len()
        }
        fn visit_characters(
            &self,
            visitor: &mut precision_wire_model::CharacterVisitor<'_>,
        ) -> ControlFlow<()> {
            self.visited.set(true);
            for character in self.spelling.chars() {
                visitor(character)?;
            }
            ControlFlow::Continue(())
        }
    }

    #[test]
    fn admitted_identity_refuses_before_replay_and_keeps_sibling() {
        let identity = InputIdentity::of_content(b"source");
        let spelling = identity.to_string();
        let visited = Cell::new(false);
        for limit in [1, u64::MAX] {
            let account = Account {
                limit,
                retained: Cell::new(0),
            };
            let context = precision_wire_model::SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let text = ObservedText {
                spelling: &spelling,
                visited: &visited,
            };
            let outcome =
                InputIdentity::parse_source_text_in(WireText::Characters(&text), &context);
            if limit == 1 {
                assert!(matches!(outcome, Err(InputIdentitySourceError::Scratch(_))));
                assert!(!visited.get());
            } else {
                assert!(matches!(outcome, Ok(ControlFlow::Continue(actual)) if actual == identity));
                assert!(visited.get());
            }
            assert_eq!(account.retained.get(), 1);
            drop(sibling);
            assert_eq!(account.retained.get(), 0);
        }
    }

    #[test]
    fn identity_visitor_cannot_complete_after_an_earlier_typed_stop() {
        let account = Account {
            limit: u64::MAX,
            retained: Cell::new(0),
        };
        let context = precision_wire_model::SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let spelling = InputIdentity::of_content(b"source").to_string();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let projection = InputIdentity::with_source(
                &precision_wire_model::ModelOperation::raw(&context),
                SourceNode::Text(WireText::Utf8(&spelling)),
                &mut |_| {
                    assert_eq!(capture.capture(), Ok(true));
                    ControlFlow::Continue(())
                },
            );
            assert!(matches!(projection, Ok(Projection::Stopped)));
            assert_eq!(account.retained.get(), 1);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        drop(sibling);
        assert_eq!(account.retained.get(), 0);
    }

    #[test]
    fn identity_source_retains_prior_typed_stop_without_constructing_a_value() {
        let spelling = InputIdentity::of_content(b"source").to_string();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                InputIdentity::parse_source_text(WireText::Utf8(&spelling)),
                Ok(ControlFlow::Break(()))
            ));
            let context = precision_wire_model::SourceContext::refusing();
            assert!(matches!(
                InputIdentity::construct_direct(
                    &precision_wire_model::ModelOperation::raw(&context),
                    SourceNode::Null
                ),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert!(matches!(
            InputIdentity::parse_source_text(WireText::Utf8(&spelling)),
            Ok(ControlFlow::Continue(_))
        ));
    }

    #[test]
    fn identity_source_does_not_relabel_an_interrupted_character_replay() {
        #[derive(Debug)]
        struct Interrupted<'a>(&'a precision_wire_model::TypedFailureCapture);
        impl precision_wire_model::WireCharacters for Interrupted<'_> {
            fn utf8_len(&self) -> usize {
                SHA256_HEX_CHARS
            }
            fn visit_characters(
                &self,
                visitor: &mut precision_wire_model::CharacterVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor('a')?;
                assert_eq!(self.0.capture(), Ok(true));
                ControlFlow::Break(())
            }
        }
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let text = Interrupted(capture);
            assert!(matches!(
                InputIdentity::parse_source_text(WireText::Characters(&text)),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
