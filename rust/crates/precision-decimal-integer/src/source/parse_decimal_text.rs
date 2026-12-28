use std::num::ParseIntError;
use std::ops::ControlFlow;
use std::str::FromStr;

use arrayvec::ArrayString;
use precision_wire_model::{ModelOperation, ProjectionError, SourceContext, WireText};

use super::DecimalSourceError;
use super::constants::MAX_DECIMAL_PREFIX_BYTES;

fn parse_prefix<T: FromStr<Err = ParseIntError>>(spelling: &str) -> Result<T, DecimalSourceError> {
    spelling
        .parse()
        .map_err(|source| DecimalSourceError::Integer {
            target: std::any::type_name::<T>(),
            source,
        })
}

/// Converts complete decoded primitive-integer text with scalar-sized parser state.
///
/// # Errors
/// Original integer, prefix-capacity, canonical-spelling or character-producer refusal.
pub fn parse_decimal_text<T: itoa::Integer + FromStr<Err = ParseIntError>>(
    text: WireText<'_>,
) -> Result<ControlFlow<(), T>, DecimalSourceError> {
    parse_decimal_text_with_context(text, None, None)
}

/// Converts decimal text under the original source account.
///
/// # Errors
/// Original source admission, decimal or character-producer refusal.
pub fn parse_decimal_text_in<T: itoa::Integer + FromStr<Err = ParseIntError>>(
    text: WireText<'_>,
    context: &precision_wire_model::SourceContext<'_>,
) -> Result<ControlFlow<(), T>, DecimalSourceError> {
    parse_decimal_text_with_context(text, Some(context), None)
}

pub(super) fn parse_decimal_text_for_model<T: itoa::Integer + FromStr<Err = ParseIntError>>(
    text: WireText<'_>,
    operation: &precision_wire_model::ModelOperation<'_, '_, '_, DecimalSourceError>,
) -> Result<ControlFlow<(), T>, DecimalSourceError> {
    parse_decimal_text_with_context(text, Some(operation.context()), Some(operation))
}

fn parse_decimal_text_with_context<T: itoa::Integer + FromStr<Err = ParseIntError>>(
    text: WireText<'_>,
    context: Option<&precision_wire_model::SourceContext<'_>>,
    model: Option<&precision_wire_model::ModelOperation<'_, '_, '_, DecimalSourceError>>,
) -> Result<ControlFlow<(), T>, DecimalSourceError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if let WireText::Utf8(spelling) = text
        && spelling.len() <= T::MAX_STR_LEN - 2
    {
        match has_canonical_unsigned_spelling(spelling, context)? {
            ControlFlow::Continue(true) => {
                return parse_borrowed_primitive(spelling, context, model);
            }
            ControlFlow::Continue(false) => {}
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
    }
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let operation = |capture: &precision_wire_model::TypedFailureCapture| {
        parse_decimal_text_captured(text, context, capture)
    };
    // The typed boundary takes the original result by value before returning it.
    let reply = size_of::<Result<ControlFlow<(), T>, DecimalSourceError>>().max(size_of::<
        Result<
            ControlFlow<(), T>,
            precision_wire_model::TypedFailureBoundaryError<DecimalSourceError>,
        >,
    >());
    // TODO: Select the original admission refusal before retiring its attempt state.
    let _scope = context
        .map(|context| {
            context.reserve(
                1,
                (size_of::<precision_wire_model::TypedFailureCapture>()
                    + reply
                    + size_of_val(&operation)
                    + size_of::<Option<precision_wire_model::ScratchGrant<'_>>>())
                    as u64,
            )
        })
        .transpose()?;
    let outcome =
        precision_wire_model::with_typed_failure_scope(operation).map_err(|error| match error {
            precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
            precision_wire_model::TypedFailureBoundaryError::Unreported => {
                DecimalSourceError::UnreportedTypedFailure
            }
        });
    // TODO: Admit the model reporter and select inner parser failures before each local grant release.
    match (model, outcome) {
        (Some(model), Err(source)) => model.fail(source).map(|_| ControlFlow::Break(())),
        (_, outcome) => outcome,
    }
}

fn has_canonical_unsigned_spelling(
    spelling: &str,
    context: Option<&SourceContext<'_>>,
) -> Result<ControlFlow<(), bool>, DecimalSourceError> {
    let inspect = || {
        let canonical = match spelling.as_bytes() {
            [b'0'] => true,
            [b'1'..=b'9', rest @ ..] => rest.iter().all(u8::is_ascii_digit),
            _ => false,
        };
        Ok(canonical)
    };
    if let Some(context) = context {
        let bytes = (size_of_val(&inspect) + size_of::<std::slice::Iter<'_, u8>>()) as u64;
        context.with_local_scratch(bytes, inspect, primitive_workspace_failure)
    } else {
        inspect().map(ControlFlow::Continue)
    }
}

fn parse_borrowed_primitive<T: itoa::Integer + FromStr<Err = ParseIntError>>(
    spelling: &str,
    context: Option<&SourceContext<'_>>,
    model: Option<&ModelOperation<'_, '_, '_, DecimalSourceError>>,
) -> Result<ControlFlow<(), T>, DecimalSourceError> {
    type Reply<T> = Result<ControlFlow<(), T>, DecimalSourceError>;
    let Some(context) = context else {
        return parse_prefix(spelling).map(ControlFlow::Continue);
    };
    let construct = |_: &precision_wire_model::TypedFailureCapture| {
        // A canonical positive spelling at least two bytes shorter than
        // the primitive's full rendered width fits at every prefix. The
        // source still owns the per-character checks and final checkpoint.
        match context.check_borrowed_text(spelling)? {
            precision_wire_model::Projection::Completed => {}
            precision_wire_model::Projection::Stopped => return Ok(ControlFlow::Break(())),
        }
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let value = parse_prefix(spelling)?;
        Ok(context.checkpoint()?.map_continue(|()| value))
    };
    let projecting = size_of::<Result<precision_wire_model::Projection, ProjectionError>>();
    let checking = size_of::<Result<ControlFlow<()>, ProjectionError>>() + size_of::<T>();
    let active = projecting.max(checking);
    let reply = if model.is_some() {
        // A checked model can keep its returned cause while its reporter runs.
        size_of::<Reply<T>>() + active
    } else {
        // In the raw constructor, no reporter runs while the source is live.
        // Keep the original cause during capture and the provider's empty tag
        // until it receives the final reply.
        let capture = size_of::<DecimalSourceError>() + size_of::<Result<bool, ProjectionError>>();
        let pending = size_of::<Option<()>>() + active.max(capture).max(size_of::<Reply<T>>());
        pending.max(size_of::<Option<Reply<T>>>())
    };
    // The local provider's result and projection poll can outlive the constructor.
    let local_return = size_of::<Option<ControlFlow<(), T>>>()
        + size_of::<Result<ControlFlow<()>, ProjectionError>>()
        + size_of::<Result<(), precision_wire_model::ScratchRefusal>>();
    let workspace = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of_val(&construct),
            size_of::<Option<precision_wire_model::TypedFailureCapture>>(),
            reply.max(local_return),
            context.local_scratch_guard_bytes(),
        ],
    )?;
    let unreported = || DecimalSourceError::UnreportedTypedFailure;
    match model {
        Some(model) => model.with_local_construction(
            workspace,
            construct,
            primitive_workspace_failure,
            unreported,
        ),
        None => ModelOperation::raw(context).with_local_construction(
            workspace,
            construct,
            primitive_workspace_failure,
            unreported,
        ),
    }
}

fn primitive_workspace_failure(source: ProjectionError) -> DecimalSourceError {
    match source {
        ProjectionError::Scratch(source) => DecimalSourceError::Scratch(source),
        source => DecimalSourceError::Projection(source),
    }
}

fn parse_decimal_text_captured<T: itoa::Integer + FromStr<Err = ParseIntError>>(
    text: WireText<'_>,
    context: Option<&precision_wire_model::SourceContext<'_>>,
    capture: &precision_wire_model::TypedFailureCapture,
) -> Result<ControlFlow<(), T>, DecimalSourceError> {
    // A converted prefix fits its primitive. Leave room for an explicit
    // plus and the next complete character, including a malformed digit.
    const NARROW_PREFIX_BYTES: usize =
        <u64 as itoa::Integer>::MAX_STR_LEN + 1 + char::MAX.len_utf8();
    if size_of::<T>() <= size_of::<u64>() {
        parse_decimal_prefix_captured::<T, NARROW_PREFIX_BYTES>(text, context, capture)
    } else {
        parse_decimal_prefix_captured::<T, MAX_DECIMAL_PREFIX_BYTES>(text, context, capture)
    }
}

/// Outcome of the bounded prefix read.
enum DecimalRead {
    Prefix { leading_zero: bool, compacted: bool },
    Stopped,
    Failed(DecimalSourceError),
}

/// Takes one more character of the decimal into its retained prefix, or ends the read with what it refuses.
fn consume_character<T, const PREFIX: usize>(
    character: char,
    prefix: &mut ArrayString<PREFIX>,
    read: &mut DecimalRead,
    capture: &precision_wire_model::TypedFailureCapture,
) -> ControlFlow<()>
where
    T: itoa::Integer + FromStr<Err = ParseIntError>,
{
    let DecimalRead::Prefix {
        leading_zero,
        compacted,
    } = read
    else {
        return ControlFlow::Break(());
    };
    if *leading_zero && character == '0' {
        *compacted = true;
        return ControlFlow::Continue(());
    }
    if *leading_zero && character.is_ascii_digit() {
        let _ = prefix.pop();
        *compacted = true;
    }
    let sign_prefix = prefix.is_empty() || matches!(prefix.as_str(), "+" | "-");
    *leading_zero = sign_prefix && character == '0';
    if let Err(source) = prefix.try_push(character) {
        *read = claim_failure(
            capture,
            DecimalSourceError::PrefixCapacity {
                required_bytes: prefix.len() + character.len_utf8(),
                capacity_bytes: prefix.capacity(),
                source,
            },
        )
        .map_or(DecimalRead::Stopped, DecimalRead::Failed);
        return ControlFlow::Break(());
    }
    if prefix.len() == 1 && matches!(character, '+' | '-') {
        return ControlFlow::Continue(());
    }
    match prefix.as_str().parse::<T>() {
        Ok(_) => ControlFlow::Continue(()),
        Err(source) => {
            *read = claim_failure(
                capture,
                DecimalSourceError::Integer {
                    target: std::any::type_name::<T>(),
                    source,
                },
            )
            .map_or(DecimalRead::Stopped, DecimalRead::Failed);
            ControlFlow::Break(())
        }
    }
}

fn parse_decimal_prefix_captured<
    T: itoa::Integer + FromStr<Err = ParseIntError>,
    const PREFIX: usize,
>(
    text: WireText<'_>,
    context: Option<&precision_wire_model::SourceContext<'_>>,
    capture: &precision_wire_model::TypedFailureCapture,
) -> Result<ControlFlow<(), T>, DecimalSourceError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let parsing = size_of::<DecimalRead>() + size_of::<Result<T, ParseIntError>>();
    let checking = size_of::<(&str, usize, bool, T)>().max(size_of::<(
        T,
        Result<ControlFlow<()>, precision_wire_model::ProjectionError>,
    )>());
    // The decoded prefix is retained across both phases. Only the last
    // primitive conversion is needed after the visitor selects its outcome.
    let _state = context
        .map(|context| {
            context.reserve(
                1,
                (size_of::<ArrayString<PREFIX>>()
                    + parsing.max(checking)
                    + size_of::<Option<precision_wire_model::ScratchGrant<'_>>>())
                    as u64,
            )
        })
        .transpose()?;
    let mut prefix = const { ArrayString::<PREFIX>::new_const() };
    let mut read = DecimalRead::Prefix {
        leading_zero: false,
        compacted: false,
    };
    let mut consume = |character: char| {
        consume_character::<T, PREFIX>(character, &mut prefix, &mut read, capture)
    };
    let consumer_grant = context
        .map(|context| {
            context.reserve(
                1,
                (size_of_val(&consume)
                    + size_of::<Option<precision_wire_model::ScratchGrant<'_>>>())
                    as u64,
            )
        })
        .transpose()?;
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
    drop(consumer_grant);
    if let DecimalRead::Failed(source) = read {
        return Err(source);
    }
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if produced.is_break() {
        return Err(DecimalSourceError::ProducerStopped);
    }
    let DecimalRead::Prefix { compacted, .. } = read else {
        return Err(DecimalSourceError::ProducerStopped);
    };
    let value = parse_prefix::<T>(prefix.as_str())?;
    let checkpoint = match context {
        Some(context) => context.checkpoint(),
        None => precision_wire_model::projection_checkpoint(),
    };
    if checkpoint?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let decoded_bytes = text.utf8_len();
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // A successfully parsed primitive has a unique decimal spelling without
    // an explicit plus, redundant leading zeroes, or a negative zero.
    let spelling = prefix.as_str();
    let canonical = !compacted
        && decoded_bytes == spelling.len()
        && !spelling.starts_with('+')
        && spelling != "-0";
    if !canonical {
        return claim_failure(capture, DecimalSourceError::NotCanonical { decoded_bytes })
            .map_or(Ok(ControlFlow::Break(())), Err);
    }
    Ok(ControlFlow::Continue(value))
}

fn claim_failure(
    capture: &precision_wire_model::TypedFailureCapture,
    failure: DecimalSourceError,
) -> Option<DecimalSourceError> {
    match capture.capture() {
        Ok(true) => Some(failure),
        Ok(false) => None,
        Err(source) => Some(source.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::{DecimalSourceError, parse_decimal_text, parse_decimal_text_in};
    use precision_wire_model::WireText;
    use std::fmt::{Debug, Display};
    use std::num::{IntErrorKind, ParseIntError};
    use std::str::FromStr;

    #[derive(Debug)]
    struct Account {
        limit: u64,
        retained: std::cell::Cell<u64>,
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

    #[test]
    fn admitted_decimal_refusal_and_success_keep_the_sibling() {
        use std::ops::ControlFlow;
        for limit in [1, u64::MAX] {
            let account = Account {
                limit,
                retained: std::cell::Cell::new(0),
            };
            let context = precision_wire_model::SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let outcome = parse_decimal_text_in::<u64>(WireText::Utf8("42"), &context);
            if limit == 1 {
                assert!(matches!(outcome, Err(DecimalSourceError::Scratch(_))));
            } else {
                assert!(matches!(outcome, Ok(ControlFlow::Continue(42))));
            }
            assert_eq!(account.retained.get(), 1);
            drop(sibling);
            assert_eq!(account.retained.get(), 0);
        }
    }

    #[test]
    fn canonical_comparison_uses_one_complete_decoded_visit() {
        use precision_wire_model::{CharacterVisitor, ProjectionError, WireCharacters};
        use std::{cell::Cell, ops::ControlFlow};

        #[derive(Debug)]
        struct Text<'a> {
            decoded: &'a str,
            reported: usize,
            stops: bool,
            visits: Cell<usize>,
        }

        impl WireCharacters for Text<'_> {
            fn utf8_len(&self) -> usize {
                self.reported
            }

            fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
                self.visits.set(self.visits.get() + 1);
                for character in self.decoded.chars() {
                    visitor(character)?;
                }
                if self.stops {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            }
        }

        let account = Account {
            limit: u64::MAX,
            retained: Cell::new(0),
        };
        let context = precision_wire_model::SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        for charged in [false, true] {
            for (decoded, reported, stops) in [
                ("42", 2, false),
                ("00", 1, false),
                ("01", 1, false),
                ("42", 3, false),
                ("4", 2, true),
            ] {
                let text = Text {
                    decoded,
                    reported,
                    stops,
                    visits: Cell::new(0),
                };
                let source = WireText::Characters(&text);
                let result = if charged {
                    parse_decimal_text_in::<u64>(source, &context)
                } else {
                    parse_decimal_text::<u64>(source)
                };
                match (decoded, reported, stops, charged) {
                    ("42", 2, false, _) => assert!(matches!(result, Ok(ControlFlow::Continue(42)))),
                    (_, _, true, true) => assert!(matches!(
                        result,
                        Err(DecimalSourceError::Projection(
                            ProjectionError::ProducerStopped
                        ))
                    )),
                    (_, _, true, false) => {
                        assert!(matches!(result, Err(DecimalSourceError::ProducerStopped)));
                    }
                    _ => assert!(
                        matches!(result, Err(DecimalSourceError::NotCanonical { decoded_bytes })
                        if decoded_bytes == reported)
                    ),
                }
                assert_eq!(text.visits.get(), 1, "{decoded:?}");
                assert_eq!(account.retained.get(), 32);
            }
        }
        drop(sibling);
        assert_eq!(account.retained.get(), 0);
    }

    fn parity<T: itoa::Integer + Debug + Display + FromStr<Err = ParseIntError>>(text: &str) {
        let owned = crate::decimal_string::parse_canonical::<T>(text);
        let source = parse_decimal_text::<T>(WireText::Utf8(text));
        assert_eq!(
            source.is_ok(),
            owned.is_ok(),
            "{} {text:?}",
            std::any::type_name::<T>()
        );
        match (text.parse::<T>(), source) {
            (Ok(expected), Ok(std::ops::ControlFlow::Continue(actual))) => {
                assert_eq!(actual.to_string(), expected.to_string());
            }
            (Ok(_), Err(DecimalSourceError::NotCanonical { decoded_bytes })) => {
                assert_eq!(decoded_bytes, text.len());
            }
            (Err(expected), Err(DecimalSourceError::Integer { target, source })) => {
                assert_eq!(target, std::any::type_name::<T>());
                assert_eq!(source.kind(), expected.kind());
            }
            (_, actual) => panic!("wrong primitive conversion stage: {actual:?}"),
        }
    }

    #[test]
    fn decoded_primitive_conversion_preserves_original_range_and_canonical_stages() {
        for text in [
            "",
            "+",
            "-",
            "0",
            "-0",
            "+0",
            "00",
            "01",
            "-01",
            "1",
            "-1",
            "255",
            "256",
            "-128",
            "-129",
            "65535",
            "65536",
            "18446744073709551615",
            "18446744073709551616",
            "18446744073709551615🦀",
            "+18446744073709551615🦀",
            "340282366920938463463374607431768211455",
            "340282366920938463463374607431768211456",
            "-170141183460469231731687303715884105728",
            "-170141183460469231731687303715884105729",
            "1e1",
            "0.0",
            "1x",
            "é",
            "0é",
            "🦀",
        ] {
            parity::<u8>(text);
            parity::<i8>(text);
            parity::<u16>(text);
            parity::<i16>(text);
            parity::<u32>(text);
            parity::<i32>(text);
            parity::<u64>(text);
            parity::<i64>(text);
            parity::<u128>(text);
            parity::<i128>(text);
        }
    }

    #[test]
    fn unbounded_leading_zeros_are_not_a_digit_limit_or_overflow() {
        let zeros = "0".repeat(100_000);
        for text in [&zeros, &format!("+{zeros}"), &format!("-{zeros}")] {
            parity::<u128>(text);
            parity::<i128>(text);
        }
        for suffix in ["1", "x", "18446744073709551616"] {
            parity::<u64>(&format!("{zeros}{suffix}"));
        }
        let error = parse_decimal_text::<u8>(WireText::Utf8("999999999999999999999999999999x"))
            .unwrap_err();
        assert!(
            matches!(error, DecimalSourceError::Integer { source, .. } if source.kind() == &IntErrorKind::PosOverflow)
        );
    }

    #[test]
    fn prior_typed_stop_precedes_decimal_conversion() {
        use std::ops::ControlFlow;
        let result = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                parse_decimal_text::<u64>(WireText::Utf8("1")),
                Ok(ControlFlow::Break(()))
            ));
            assert!(matches!(
                parse_decimal_text_in::<u64>(
                    WireText::Utf8("1"),
                    &precision_wire_model::SourceContext::refusing()
                ),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}

#[cfg(test)]
mod prefix_retention_tests {
    use super::{DecimalSourceError, parse_decimal_text};
    use precision_wire_model::WireText;
    use std::num::{IntErrorKind, ParseIntError};
    use std::str::FromStr;

    fn compare<T: itoa::Integer + FromStr<Err = ParseIntError>>(text: &str) -> bool {
        let expected = text
            .parse::<T>()
            .err()
            .expect("invalid suffix is refused by original parser");
        assert_eq!(expected.kind(), &IntErrorKind::InvalidDigit);
        let source = std::panic::catch_unwind(|| parse_decimal_text::<T>(WireText::Utf8(text)));
        eprintln!(
            "prefix retention {} bytes {}: panic={}",
            text.len(),
            std::any::type_name::<T>(),
            source.is_err()
        );
        match source {
            Err(_) => false,
            Ok(Err(DecimalSourceError::Integer { target, source })) => {
                assert_eq!(target, std::any::type_name::<T>());
                assert_eq!(source.kind(), expected.kind());
                true
            }
            Ok(_) => panic!("original invalid suffix cause was not retained"),
        }
    }

    #[test]
    fn prefix_retention_never_panics_before_the_original_invalid_scalar_cause() {
        let mut healthy = true;
        for zero_count in [1, 100_000] {
            let zeros = "0".repeat(zero_count);
            healthy &= compare::<i128>(&format!(
                "-{zeros}170141183460469231731687303715884105728🦀"
            ));
            healthy &= compare::<u128>(&format!(
                "+{zeros}340282366920938463463374607431768211455🦀"
            ));
        }
        assert!(
            healthy,
            "bounded parser must preserve invalid-scalar refusal without unwinding"
        );
    }
}
