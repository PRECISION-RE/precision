use std::ops::ControlFlow;

use precision_wire_model::{CharacterVisitor, SourceNumber, WireCharacters};

use super::super::checked_number_source::CheckedNumberSource;

#[derive(Debug)]
pub(super) struct CheckedNumberText<'source, 'checkpoint> {
    pub(super) source: CheckedNumberSource<'source, 'checkpoint>,
}

impl CheckedNumberText<'_, '_> {
    fn add_exponent_sign(&self) -> bool {
        self.source.number.exponent_offset().is_some_and(|offset| {
            !matches!(
                self.source.number.bytes().get(offset + 1).copied(),
                Some(b'+' | b'-')
            )
        })
    }
}

impl WireCharacters for CheckedNumberText<'_, '_> {
    fn utf8_len(&self) -> usize {
        self.source.number.bytes().len() + usize::from(self.add_exponent_sign())
    }

    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        let mut index = 0;
        let exponent = self.source.number.exponent_offset();
        let add_sign = self.add_exponent_sign();
        self.source.visit_bytes(&mut |byte| {
            let current = index;
            index += 1;
            if exponent == Some(current) {
                visitor('e')?;
                if add_sign {
                    (self.source.checkpoint)()?;
                    visitor('+')?;
                }
                ControlFlow::Continue(())
            } else {
                visitor(char::from(byte))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn checked_spelling_matches_normalized_exponents_and_stops_before_inserted_sign() {
        for (spelling, expected) in [
            (b"1E3".as_slice(), "1e+3"),
            (b"-1e-3", "-1e-3"),
            (b"1.25", "1.25"),
        ] {
            let mut tokenizer = justjson::parser::Tokenizer::for_json_bytes(spelling);
            let (_, justjson::CheckedToken::Number(number)) = tokenizer
                .next_checked_with_span(&mut || Ok::<(), ()>(()))
                .unwrap()
                .unwrap()
            else {
                panic!("expected number");
            };
            let checkpoint = || ControlFlow::Continue(());
            let source = CheckedNumberText {
                source: CheckedNumberSource {
                    number,
                    offset: 0,
                    checkpoint: &checkpoint,
                },
            };
            let mut actual = String::new();
            assert!(
                source
                    .visit_characters(&mut |character| {
                        actual.push(character);
                        ControlFlow::Continue(())
                    })
                    .is_continue()
            );
            assert_eq!(actual, expected);
            assert_eq!(source.utf8_len(), expected.len());
        }
        let mut tokenizer = justjson::parser::Tokenizer::for_json_bytes(b"1E3");
        let (_, justjson::CheckedToken::Number(number)) = tokenizer
            .next_checked_with_span(&mut || Ok::<(), ()>(()))
            .unwrap()
            .unwrap()
        else {
            panic!("expected number");
        };
        let calls = Cell::new(0);
        let checkpoint = || {
            calls.set(calls.get() + 1);
            if calls.get() == 3 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let source = CheckedNumberText {
            source: CheckedNumberSource {
                number,
                offset: 0,
                checkpoint: &checkpoint,
            },
        };
        let mut actual = String::new();
        assert!(
            source
                .visit_characters(&mut |character| {
                    actual.push(character);
                    ControlFlow::Continue(())
                })
                .is_break()
        );
        assert_eq!(actual, "1e");
    }
}
