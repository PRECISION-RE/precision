use std::ops::ControlFlow;

use precision_wire_model::{
    SourceNode, SourceNumber, SourceObjectProvider, SourcePosition, SourceProvider, SourceVisitor,
    WireCharacters, WireText, source_object_root,
};

use super::super::checked_number_source::CheckedNumberSource;
use super::checked_number_text::CheckedNumberText;
use super::constants::NUMBER_MEMBER;
use super::number_text::NumberText;

const DECIMAL_RADIX: u64 = 10;

#[derive(Debug)]
struct NumberObject<Text: WireCharacters>(Text);

impl<Text: WireCharacters> SourceProvider for NumberObject<Text> {
    fn check_buffered_container(
        &self,
    ) -> Result<ControlFlow<()>, precision_wire_model::BufferedSourceError> {
        Ok(ControlFlow::Continue(()))
    }

    fn visit_staged_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::ProjectionError> {
        Ok(self.visit_source_position(position, visitor))
    }

    fn visit_source_position(
        &self,
        _: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        visitor(SourceNode::Text(WireText::Characters(&self.0)))
    }

    fn visit_buffered_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::BufferedSourceError> {
        Ok(self.visit_source_position(position, visitor))
    }
}

impl<Text: WireCharacters> SourceObjectProvider for NumberObject<Text> {
    fn visit_member_positions(
        &self,
        visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        visitor(WireText::Utf8(NUMBER_MEMBER), SourcePosition::new(0))
    }
}

/// Workspace held by numeric classification or by the chosen borrowed number scope.
pub(in crate::codec::source) fn buffered_number_workspace_bytes(checked: bool) -> usize {
    let object_scope = size_of::<precision_wire_model::SourceObject<'_>>()
        + size_of::<&dyn SourceObjectProvider>()
        + size_of::<&mut SourceVisitor<'_>>();
    if checked {
        let classification = size_of::<(bool, u64, usize, bool)>()
            + size_of::<(&mut bool, &mut u64, &mut usize, &mut bool)>()
            + size_of::<Option<u64>>()
            + size_of::<&justjson::CheckedNumber<'_>>()
            + size_of::<&mut dyn FnMut(u8) -> ControlFlow<()>>()
            + size_of::<
                &mut dyn FnMut() -> Result<
                    (),
                    super::super::checked_checkpoint_stop::CheckedCheckpointStop,
                >,
            >()
            + size_of::<
                Result<
                    ControlFlow<()>,
                    super::super::checked_checkpoint_stop::CheckedCheckpointStop,
                >,
            >();
        size_of::<NumberObject<CheckedNumberText<'_, '_>>>() + object_scope.max(classification)
    } else {
        size_of::<NumberObject<NumberText<'_>>>()
            + object_scope.max(size_of::<Result<u64, std::num::ParseIntError>>())
    }
}

pub(in crate::codec::source) fn checked_buffered_number_root(
    source: CheckedNumberSource<'_, '_>,
    visitor: &mut SourceVisitor<'_>,
) -> ControlFlow<()> {
    if source.number.decimal_offset().is_some() || source.number.exponent_offset().is_some() {
        return source_object_root(&NumberObject(CheckedNumberText { source }), visitor);
    }
    let mut negative = false;
    let mut value = 0_u64;
    let mut index = 0;
    let mut too_large = false;
    let flow = source.visit_bytes(&mut |byte| {
        if index == 0 && byte == b'-' {
            negative = true;
        } else {
            let limit = if negative {
                i64::MAX as u64 + 1
            } else {
                u64::MAX
            };
            let next = value
                .checked_mul(DECIMAL_RADIX)
                .and_then(|value| value.checked_add(u64::from(byte - b'0')));
            #[expect(
                clippy::single_match_else,
                reason = "a fitting value and an overflow are two arms of equal standing"
            )]
            match next.filter(|value| *value <= limit) {
                Some(next) => value = next,
                None => {
                    too_large = true;
                    return ControlFlow::Break(());
                }
            }
        }
        index += 1;
        ControlFlow::Continue(())
    });
    if flow.is_break() && !too_large {
        return ControlFlow::Break(());
    }
    if !(too_large || negative && value == 0) {
        return visitor(SourceNode::NumberView(&source));
    }
    source_object_root(&NumberObject(CheckedNumberText { source }), visitor)
}

pub(in crate::codec::source) fn buffered_number_root(
    spelling: &str,
    visitor: &mut SourceVisitor<'_>,
) -> ControlFlow<()> {
    let machine_integer = if spelling.starts_with('-') {
        spelling != "-0" && spelling.parse::<i64>().is_ok()
    } else {
        spelling.parse::<u64>().is_ok()
    };
    if machine_integer {
        return visitor(SourceNode::Number(spelling));
    }
    source_object_root(&NumberObject(NumberText(spelling)), visitor)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_buffering_preserves_machine_classification_and_normalized_text() {
        for (spelling, expected_text) in [
            ("18446744073709551615", None),
            ("-9223372036854775808", None),
            ("18446744073709551616", Some("18446744073709551616")),
            ("-9223372036854775809", Some("-9223372036854775809")),
            ("-0", Some("-0")),
            ("1E3", Some("1e+3")),
        ] {
            let mut tokenizer = justjson::parser::Tokenizer::for_json_bytes(spelling.as_bytes());
            let (_, justjson::CheckedToken::Number(number)) = tokenizer
                .next_checked_with_span(&mut || Ok::<(), ()>(()))
                .unwrap()
                .unwrap()
            else {
                panic!("expected number");
            };
            let checkpoint = || ControlFlow::Continue(());
            let source = CheckedNumberSource {
                number,
                offset: 0,
                checkpoint: &checkpoint,
            };
            let mut observed = None;
            assert!(
                checked_buffered_number_root(source, &mut |node| {
                    match node {
                        SourceNode::NumberView(_) => observed = Some(None),
                        SourceNode::Object(object) => {
                            assert!(
                                object
                                    .visit_source_members(&mut |name, value| {
                                        assert_eq!(
                                            name.try_equals(NUMBER_MEMBER).unwrap(),
                                            std::ops::ControlFlow::Continue(true)
                                        );
                                        value.visit_source_root(&mut |node| {
                                            let SourceNode::Text(text) = node else {
                                                panic!("expected numeric text");
                                            };
                                            let mut output = String::new();
                                            assert!(
                                                text.visit_characters(&mut |character| {
                                                    output.push(character);
                                                    ControlFlow::Continue(())
                                                })
                                                .is_continue()
                                            );
                                            observed = Some(Some(output));
                                            ControlFlow::Continue(())
                                        })
                                    })
                                    .is_continue()
                            );
                        }
                        _ => panic!("unexpected buffered number"),
                    }
                    ControlFlow::Continue(())
                })
                .is_continue()
            );
            assert_eq!(
                observed.as_ref().map(|text| text.as_deref()),
                Some(expected_text)
            );
        }
    }

    #[test]
    fn checked_classification_stops_before_the_numeric_consumer() {
        let mut tokenizer = justjson::parser::Tokenizer::for_json_bytes(b"18446744073709551615");
        let (_, justjson::CheckedToken::Number(number)) = tokenizer
            .next_checked_with_span(&mut || Ok::<(), ()>(()))
            .unwrap()
            .unwrap()
        else {
            panic!("expected number");
        };
        let calls = std::cell::Cell::new(0);
        let checkpoint = || {
            calls.set(calls.get() + 1);
            if calls.get() == 3 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let source = CheckedNumberSource {
            number,
            offset: 0,
            checkpoint: &checkpoint,
        };
        let mut visits = 0;
        assert!(
            checked_buffered_number_root(source, &mut |_| {
                visits += 1;
                ControlFlow::Continue(())
            })
            .is_break()
        );
        assert_eq!(calls.get(), 3);
        assert_eq!(visits, 0);
    }
}
