use std::ops::ControlFlow;

use std::convert::Infallible;

use justjson::{JsonString, parser::Token};
use precision_bounded_text::{DecodedText, TextKind, TextValueError, validate_decoded_text};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{CharacterVisitor, WireCharacters, WireNode, WireText, WireValue};

use super::{SourceKind, SourceMode, SourceTextError, visit_source};

/// Borrows a JSON string body only when it needs no decoding.
pub(super) fn plain_string_body(body: &[u8]) -> Option<&str> {
    let end = body
        .iter()
        .position(|&byte| matches!(byte, b'"' | b'\\' | 0..=0x1f))?;
    if body.get(end) != Some(&b'"') {
        return None;
    }
    std::str::from_utf8(body.get(..end)?).ok()
}

/// Immutable library-decoded JSON string borrowing its encoded source.
#[derive(Debug, Clone)]
pub struct SourceText<'a> {
    parsed: JsonString<'a>,
}

impl<'a> SourceText<'a> {
    pub(super) fn from_token(parsed: JsonString<'a>) -> Self {
        Self { parsed }
    }

    pub(super) fn wire_text(&self) -> WireText<'_> {
        match self.parsed.as_str() {
            Some(text) => WireText::Utf8(text),
            None => WireText::Characters(self),
        }
    }

    /// Validates a complete JSON string through the shared source grammar.
    ///
    /// # Errors
    /// Original traversal, internal delivery or distinct non-string root refusal.
    pub fn parse<A: ResourceAdmission + ?Sized>(
        json: &'a str,
        memory: &ScopedMemory<'_, A>,
    ) -> Result<Self, SourceTextError<A::Error>> {
        Self::parse_bytes(json.as_bytes(), memory)
    }

    /// Validates a borrowed byte source, retaining original UTF-8 failures.
    ///
    /// # Errors
    /// The same typed traversal and root-shape refusals as [`Self::parse`].
    pub fn parse_bytes<A: ResourceAdmission + ?Sized>(
        json: &'a [u8],
        memory: &ScopedMemory<'_, A>,
    ) -> Result<Self, SourceTextError<A::Error>> {
        let mut root = None;
        let span = visit_source(json, memory, SourceMode::Document, &mut |event| {
            if root.is_none() {
                root = Some(match event.token {
                    Token::String(value) => Ok(value),
                    token => Err(SourceKind::from(&token)),
                });
            }
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        })
        .map_err(|source| SourceTextError::Traversal { source })?;
        Self::from_completed_root(root, span.start)
    }

    fn from_completed_root<Admission: std::error::Error + 'static>(
        root: Option<Result<JsonString<'a>, SourceKind>>,
        offset: usize,
    ) -> Result<Self, SourceTextError<Admission>> {
        match root {
            Some(Ok(parsed)) => Ok(Self { parsed }),
            Some(Err(found)) => Err(SourceTextError::NotString { offset, found }),
            None => Err(SourceTextError::Traversal {
                source: crate::codec::SourceStructureError::MissingRoot { offset }.into(),
            }),
        }
    }

    /// Applies the domain text predicate to decoded characters.
    ///
    /// # Errors
    ///
    /// Returns the original kind-specific text validation failure.
    pub fn validate<K: TextKind>(&self) -> Result<(), TextValueError> {
        validate_decoded_text::<K>(self)
    }
}

impl DecodedText for SourceText<'_> {
    fn utf8_len(&self) -> usize {
        self.parsed.decoded_len()
    }

    fn characters(&self) -> impl Iterator<Item = char> {
        self.parsed.decoded()
    }
}

impl WireCharacters for SourceText<'_> {
    fn utf8_len(&self) -> usize {
        self.parsed.decoded_len()
    }

    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        for character in self.parsed.decoded() {
            visitor(character)?;
        }
        ControlFlow::Continue(())
    }
}

impl WireValue for SourceText<'_> {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        visitor(WireNode::Text(self.wire_text()))
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use crate::codec::SourceError;
    use precision_bounded_text::{BoundedText, DecodedText};
    use precision_claims::{CommentKind, ProducerNameKind};
    use precision_resource_bounds::ResourceBounds;
    use precision_resource_bounds::ScopedMemory;
    use precision_wire_model::project;

    use super::{ControlFlow, SourceText, SourceTextError, WireCharacters, WireNode, WireText};

    #[test]
    fn library_decoded_lengths_and_domain_predicates_match_real_text_models() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        for (json, decoded) in [
            (r#""""#, ""),
            (r#""\u0061""#, "a"),
            (r#""\u00e9""#, "é"),
            (r#""\uD801\uDC00""#, "𐐀"),
            (r#""\"\\\/\b\f\n\r\t""#, "\"\\/\u{8}\u{c}\n\r\t"),
            (r#""é𐐀""#, "é𐐀"),
            (r#""\u2003a""#, "\u{2003}a"),
            (r#""a\u00a0""#, "a\u{a0}"),
            (r#""a\n\tb\n""#, "a\n\tb\n"),
            (r#""\u0000""#, "\u{0}"),
        ] {
            let source = SourceText::parse(json, &memory).unwrap();
            assert_eq!(DecodedText::utf8_len(&source), decoded.len());
            assert_eq!(WireCharacters::utf8_len(&source), decoded.len());
            assert_eq!(
                source.characters().collect::<String>(),
                decoded,
                "JSON source {json}"
            );
            assert_eq!(
                source.characters().map(char::len_utf8).sum::<usize>(),
                decoded.len()
            );
            assert_eq!(
                source.validate::<ProducerNameKind>(),
                BoundedText::<ProducerNameKind>::new(decoded).map(|_| ())
            );
            assert_eq!(
                source.validate::<CommentKind>(),
                BoundedText::<CommentKind>::new(decoded).map(|_| ())
            );
            let encoded = source.parsed.as_json_str().unwrap();
            assert!(std::ptr::eq(
                encoded.as_ptr(),
                json.as_ptr().wrapping_add(1)
            ));
        }
    }

    #[test]
    fn huge_escaped_source_keeps_library_borrowing_and_immediate_callback_stop() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let json = format!("\"{}\"", "\\u0061".repeat(262_144));
        let source = SourceText::parse(&json, &memory).unwrap();
        assert_eq!(DecodedText::utf8_len(&source), 262_144);
        assert_eq!(source.characters().count(), 262_144);
        assert!(std::ptr::eq(
            source.parsed.as_json_str().unwrap().as_ptr(),
            json.as_ptr().wrapping_add(1)
        ));
        let projected = project(&source, &mut |node| {
            let WireNode::Text(WireText::Characters(view)) = node else {
                panic!("escaped source uses the decoded character view")
            };
            let mut visits = 0;
            assert_eq!(
                view.visit_characters(&mut |_| {
                    visits += 1;
                    ControlFlow::Break(())
                }),
                ControlFlow::Break(())
            );
            assert_eq!(visits, 1);
            assert!(matches!(
                source.validate::<ProducerNameKind>(),
                Err(precision_bounded_text::TextValueError::TooLong {
                    actual_bytes: 262_144,
                    ..
                })
            ));
            ControlFlow::Continue(())
        });
        assert!(matches!(
            projected,
            Ok(precision_wire_model::Projection::Completed)
        ));
    }

    #[test]
    fn root_shape_and_lexical_causes_remain_distinct_and_walkable() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        for json in ["null", "true", "1", "[]", "{}"] {
            let error = SourceText::parse(json, &memory).unwrap_err();
            assert!(matches!(
                error,
                SourceTextError::NotString { offset: 0, .. }
            ));
        }
        for json in [
            r#""\uD800""#,
            r#""\uDC00""#,
            r#""\uZZZZ""#,
            r#""\q""#,
            r#""ok" trailing"#,
            "\"unfinished",
            "\"raw\nline\"",
        ] {
            let error = SourceText::parse(json, &memory).unwrap_err();
            assert!(
                matches!(
                    error,
                    SourceTextError::Traversal {
                        source: SourceError::Lexical { .. }
                    }
                ),
                "{json}"
            );
            let lexical = error
                .source()
                .unwrap()
                .source()
                .unwrap()
                .downcast_ref::<justjson::Error>()
                .unwrap();
            assert!(lexical.offset() <= json.len());
        }
        let trailing = SourceText::parse(r#""ok" null"#, &memory).unwrap_err();
        assert!(
            matches!(trailing, SourceTextError::Traversal { source: SourceError::Grammar(cause) } if cause.offset == 5)
        );
        let invalid = SourceText::parse_bytes(&[b'"', 0xc2, b'A', b'"'], &memory).unwrap_err();
        let SourceTextError::Traversal {
            source: SourceError::Lexical { offset: 2, source },
        } = invalid
        else {
            panic!("UTF-8 failure retains its detection offset")
        };
        assert!(matches!(source.kind(), justjson::ErrorKind::Utf8 { .. }));
        assert!(
            source
                .source()
                .unwrap()
                .downcast_ref::<std::str::Utf8Error>()
                .is_some()
        );
    }
}

#[cfg(test)]
mod structure_tests {
    use super::{SourceText, SourceTextError};
    use crate::codec::{Expectation, SourceError, SourceStructureError};
    use precision_resource_bounds::ScopedMemory;
    use precision_resource_bounds::{ResourceBoundError, ResourceBounds};
    use std::error::Error;

    #[test]
    fn absent_completed_root_is_an_internal_delivery_failure() {
        let error = SourceText::from_completed_root::<ResourceBoundError>(None, 13).unwrap_err();
        assert!(matches!(
            error,
            SourceTextError::Traversal {
                source: SourceError::Structure(SourceStructureError::MissingRoot { offset: 13 })
            }
        ));
        assert_eq!(
            error
                .source()
                .unwrap()
                .source()
                .unwrap()
                .downcast_ref::<SourceStructureError>(),
            Some(&SourceStructureError::MissingRoot { offset: 13 })
        );
    }

    #[test]
    fn complete_input_validation_precedes_non_string_root_shape() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        for (bytes, offset, expected) in [
            (b"[] null".as_slice(), 3, Expectation::End),
            (b"[1,]".as_slice(), 3, Expectation::Value),
            (b"{\"x\":}".as_slice(), 5, Expectation::Value),
        ] {
            let error = SourceText::parse_bytes(bytes, &memory).unwrap_err();
            assert!(
                matches!(error, SourceTextError::Traversal { source: SourceError::Grammar(cause) }
                if cause.offset == offset && cause.expected == expected)
            );
            assert_eq!(memory.retained_bytes(), 0);
        }
        let error =
            SourceText::parse_bytes(&[b'[', b'"', 0xc2, b'A', b'"', b']'], &memory).unwrap_err();
        let SourceTextError::Traversal {
            source: SourceError::Lexical { offset: 3, source },
        } = error
        else {
            panic!("invalid ignored string must precede the non-string root refusal")
        };
        assert!(matches!(source.kind(), justjson::ErrorKind::Utf8 { .. }));
        assert!(
            source
                .source()
                .unwrap()
                .downcast_ref::<std::str::Utf8Error>()
                .is_some()
        );
        assert_eq!(memory.retained_bytes(), 0);
        assert!(SourceText::parse(r#""fresh""#, &memory).is_ok());
    }
}
