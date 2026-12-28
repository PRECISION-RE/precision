use std::ops::{ControlFlow, Range};

use justjson::{CheckedToken, CheckedTokenError, parser::Tokenizer};
use precision_binary_model::SHA256_HEX_CHARS;
use precision_decimal_integer::MAX_SAFE_JSON_INTEGER;

use super::CatalogRoot;
use crate::Sequence;

const FIRST_MEMBER: &[u8] = b"{\"cumulative_bytes\":";
const INCARNATION_MEMBER: &[u8] = b",\"incarnation\":\"";
const NAMESPACE_COUNT_MEMBER: &[u8] = b"\",\"namespace_count\":";
const REVISION_MEMBER: &[u8] = b",\"revision\":\"";
const END: &[u8] = b"\"}";
const MAX_DECIMAL_DIGITS: usize = 20;
const FIXED_BYTES: usize = FIRST_MEMBER.len()
    + INCARNATION_MEMBER.len()
    + NAMESPACE_COUNT_MEMBER.len()
    + REVISION_MEMBER.len()
    + END.len()
    + SHA256_HEX_CHARS;
const MAX_LITERAL_BYTES: usize = FIXED_BYTES + 3 * MAX_DECIMAL_DIGITS;

/// Value bytes when each of the three encoded counters has one digit.
pub(super) const MINIMUM_VALUE_BYTES: usize = FIXED_BYTES + 3;

pub(super) fn fits_literal(bytes: &[u8]) -> bool {
    bytes.len() <= MAX_LITERAL_BYTES
}

type LexicalOutcome<'source> =
    Result<Option<(Range<usize>, CheckedToken<'source>)>, CheckedTokenError<()>>;

pub(super) const fn checked_lexical_workspace_bytes() -> usize {
    size_of::<Tokenizer<'_, false>>() + size_of::<LexicalOutcome<'_>>()
}

/// Keeps the source tokenizer's checkpoint cadence for an already proven literal.
pub(super) fn check_literal(
    bytes: &[u8],
    mut check: impl FnMut() -> Result<(), ()>,
) -> Result<ControlFlow<()>, justjson::Error> {
    if check().is_err() {
        return Ok(ControlFlow::Break(()));
    }
    let mut tokenizer = Tokenizer::for_json_bytes(bytes);
    loop {
        match tokenizer.next_checked_with_span(&mut check) {
            Ok(Some(_)) => {}
            Ok(None) => {
                return Ok(match check() {
                    Ok(()) => ControlFlow::Continue(()),
                    Err(()) => ControlFlow::Break(()),
                });
            }
            Err(CheckedTokenError::Checkpoint(())) => return Ok(ControlFlow::Break(())),
            Err(CheckedTokenError::Lexical(source)) => return Err(source),
        }
    }
}

/// Reads the exact compact spelling of the current four scalar members.
pub(super) fn parse(bytes: &[u8]) -> Option<CatalogRoot> {
    let bytes = bytes.strip_prefix(FIRST_MEMBER)?;
    let (cumulative_bytes, rest) = decimal_before(bytes, b',')?;
    let bytes = rest.strip_prefix(INCARNATION_MEMBER)?;
    let (digest, rest) = bytes.split_first_chunk::<SHA256_HEX_CHARS>()?;
    let incarnation = std::str::from_utf8(digest).ok()?.parse().ok()?;
    let bytes = rest.strip_prefix(NAMESPACE_COUNT_MEMBER)?;
    let (namespace_count, rest) = decimal_before(bytes, b',')?;
    if i128::from(cumulative_bytes) > MAX_SAFE_JSON_INTEGER
        || i128::from(namespace_count) > MAX_SAFE_JSON_INTEGER
    {
        return None;
    }
    let bytes = rest.strip_prefix(REVISION_MEMBER)?;
    let (revision, rest) = decimal_before(bytes, b'"')?;
    if rest != END {
        return None;
    }
    Some(CatalogRoot {
        incarnation,
        revision: Sequence::new(revision),
        namespace_count,
        cumulative_bytes,
    })
}

fn decimal_before(bytes: &[u8], delimiter: u8) -> Option<(u64, &[u8])> {
    let end = bytes
        .iter()
        .take(MAX_DECIMAL_DIGITS + 1)
        .position(|byte| *byte == delimiter)?;
    let (digits, rest) = bytes.split_at(end);
    if digits.is_empty()
        || !digits.iter().all(u8::is_ascii_digit)
        || digits.len() > 1 && digits.first() == Some(&b'0')
    {
        return None;
    }
    let integer = std::str::from_utf8(digits).ok()?.parse().ok()?;
    Some((integer, rest))
}

#[cfg(test)]
mod tests {
    use precision_binary_model::InputIdentity;
    use precision_project_format::encode_record;

    use super::*;

    #[test]
    fn the_literal_path_accepts_only_the_canonical_scalar_spelling() {
        let root = CatalogRoot {
            incarnation: InputIdentity::from_digest([0xab; 32]),
            revision: Sequence::new(u64::MAX),
            namespace_count: 0,
            cumulative_bytes: u64::try_from(MAX_SAFE_JSON_INTEGER).unwrap(),
        };
        let canonical = encode_record(&root).unwrap();
        let minimum = encode_record(&root.without_counters()).unwrap();
        assert_eq!(minimum.len(), MINIMUM_VALUE_BYTES);
        assert_eq!(parse(&canonical), Some(root));

        let text = std::str::from_utf8(&canonical).unwrap();
        for noncanonical in [
            text.replace("9007199254740991", "9007199254740992"),
            text.replace("18446744073709551615", "18446744073709551616"),
            text.replace("18446744073709551615", "018446744073709551615"),
            text.replace("namespace_count\":0", "namespace_count\":-0"),
            text.replace("namespace_count\":0", "namespace_count\": 0"),
            text.replace("abababab", "ABABABAB"),
            format!("{text}\n"),
        ] {
            assert!(parse(noncanonical.as_bytes()).is_none(), "{noncanonical}");
        }
    }
}
