use std::str::Utf8Error;

use precision_binary_model::SHA256_HEX_CHARS;
use precision_bounded_text::{TextKind, accepts_plain_text, plain_text_predicate_workspace_bytes};

use super::StoredObjectModel;
use super::element::{decimal_workspace_bytes, read_canonical_unsigned_value};

pub(super) const NUMBER_SCRATCH: u64 = {
    let scanning = decimal_workspace_bytes();
    let comparing = size_of::<Option<(u64, &[u8])>>() + size_of::<i128>();
    (if scanning > comparing {
        scanning
    } else {
        comparing
    }) as u64
};
const TEXT_TAIL_SCRATCH: u64 = {
    let locating = size_of::<(&[u8], usize, Option<&u8>)>();
    let decoding = size_of::<(&[u8], Result<&str, Utf8Error>)>();
    let checking = size_of::<&[u8]>() + plain_text_predicate_workspace_bytes();
    let phase = if locating > decoding {
        locating
    } else {
        decoding
    };
    (if phase > checking { phase } else { checking }) as u64
};
pub(super) const TEXT_SCRATCH: u64 = TEXT_TAIL_SCRATCH + size_of::<&[u8]>() as u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiteralReader {
    Local,
    PlainText,
    OptionalPlainText,
    OptionalObject,
    OutputScopes,
}

/// A complete canonical member spelling accepted by a declared model.
#[derive(Debug, Clone, Copy)]
pub struct StoredMemberLiteral {
    pub(super) read_tail: fn(&[u8]) -> Option<&[u8]>,
    pub(super) scratch: u64,
    reader: LiteralReader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StoredLiteralReplay {
    Direct,
    Local,
    OutputScopes(u16),
}

/// Bounded text policy for an exact string token observed by the original grammar.
#[derive(Debug, Clone, Copy)]
pub struct StoredFirstText {
    accepts: fn(&str) -> bool,
}

impl StoredFirstText {
    /// Checks the exact original plain string under the same bounded-text policy.
    #[must_use]
    pub const fn bounded<K: TextKind>() -> Self {
        Self {
            accepts: accepts_plain_text::<K>,
        }
    }

    pub(super) const fn workspace_bytes() -> usize {
        let checking = size_of::<(&[u8], Option<&[u8]>, &u8)>();
        let decoding = size_of::<(&[u8], Result<&str, Utf8Error>)>();
        let policy = plain_text_predicate_workspace_bytes();
        let active = if checking > decoding {
            checking
        } else {
            decoding
        };
        size_of::<Self>() + if active > policy { active } else { policy }
    }

    pub(super) fn accepts(self, token: &[u8]) -> bool {
        let [b'"', body @ .., b'"'] = token else {
            return false;
        };
        if body
            .iter()
            .any(|&byte| matches!(byte, b'"' | b'\\' | 0..=0x1f))
        {
            return false;
        }
        std::str::from_utf8(body).is_ok_and(self.accepts)
    }
}

impl StoredMemberLiteral {
    /// A quoted, lowercase SHA-256 digest.
    pub const SHA256: Self = Self::new(sha256_tail, 0);

    /// The empty array. Other arrays use the declared member model.
    pub const EMPTY_ARRAY: Self = Self::new(empty_array_tail, 0);

    /// Either canonical image-stage spelling.
    pub const IMAGE_STAGE: Self = Self::new(image_stage_tail, 0);

    /// A canonical array of complete address or type output scopes.
    /// The ordered selector replays each scope and set element checkpoint.
    pub const OUTPUT_SCOPES: Self = Self {
        read_tail: super::output_scope::observed_scope_tail,
        scratch: super::output_scope::OBSERVED_SCOPE_SCRATCH,
        reader: LiteralReader::OutputScopes,
    };

    /// An unquoted canonical integer in the u32 range.
    pub const U32: Self = Self::new(u32_tail, NUMBER_SCRATCH);

    /// An unescaped, canonical string that satisfies the same bounded-text policy as the model.
    #[must_use]
    pub const fn bounded_text<K: TextKind>() -> Self {
        Self {
            read_tail: bounded_text_tail::<K>,
            scratch: TEXT_TAIL_SCRATCH,
            reader: LiteralReader::PlainText,
        }
    }

    /// Either a canonical bounded string or an explicit null.
    #[must_use]
    pub const fn optional_bounded_text<K: TextKind>() -> Self {
        Self {
            read_tail: optional_bounded_text_tail::<K>,
            scratch: TEXT_TAIL_SCRATCH,
            reader: LiteralReader::OptionalPlainText,
        }
    }

    /// A complete object with an exact member layout in both emission modes.
    /// A model without declared member literals always uses typed validation.
    #[must_use]
    pub const fn object<Root: StoredObjectModel<N>, const N: usize>() -> Self {
        if N <= u8::MAX as usize && ascii_names_in_order(&Root::MEMBERS) {
            return Self::compact_object::<Root, N>();
        }
        let scratch = match Root::MEMBER_LITERALS {
            Some(literals) => {
                let order = (size_of::<core::slice::Windows<'_, &str>>()
                    + 2 * size_of::<core::str::EncodeUtf16<'_>>()
                    + size_of::<&[&str]>()) as u64;
                let scan = object_workspace(literals);
                if order > scan { order } else { scan }
            }
            None => 0,
        };
        Self::new(nested_object_tail::<Root, N>, scratch)
    }

    /// A canonical optional object, whose null spelling uses the direct literal reader.
    #[must_use]
    pub const fn optional_object<Root: StoredObjectModel<N>, const N: usize>() -> Self {
        Self {
            read_tail: optional_object_tail::<Root, N>,
            scratch: Self::object::<Root, N>().scratch,
            reader: LiteralReader::OptionalObject,
        }
    }

    const fn new(read_tail: fn(&[u8]) -> Option<&[u8]>, scratch: u64) -> Self {
        Self {
            read_tail,
            scratch,
            reader: LiteralReader::Local,
        }
    }

    const fn compact_object<Root: StoredObjectModel<N>, const N: usize>() -> Self {
        let scratch = match Root::MEMBER_LITERALS {
            Some(literals) => {
                let naming = size_of::<(&[u8], &str, Option<&[u8]>, bool)>() as u64;
                let dispatch =
                    size_of::<(&[u8], &[StoredMemberLiteral; N], fn(&[u8]) -> Option<&[u8]>)>()
                        as u64;
                let mut active = if naming > dispatch { naming } else { dispatch };
                let mut rest: &[StoredMemberLiteral] = literals;
                while let [literal, following @ ..] = rest {
                    if literal.scratch > active {
                        active = literal.scratch;
                    }
                    rest = following;
                }
                active.saturating_add(size_of::<u8>() as u64)
            }
            None => 0,
        };
        Self::new(compact_object_tail::<Root, N>, scratch)
    }

    pub(super) fn reads_nonempty_scopes(self, source: &[u8]) -> bool {
        self.reader == LiteralReader::OutputScopes && !source.starts_with(b"[]")
    }

    /// Reads an original literal only while its actual variant has room.
    pub(super) fn read_tail_in<'source>(
        &self,
        source: &'source [u8],
        available: usize,
    ) -> Option<&'source [u8]> {
        match self.reader {
            LiteralReader::OptionalObject | LiteralReader::OptionalPlainText
                if source.starts_with(b"null") =>
            {
                source.get(4..)
            }
            LiteralReader::OutputScopes if source.starts_with(b"[]") => source.get(2..),
            _ if self.scratch <= available as u64 => (self.read_tail)(source),
            _ => None,
        }
    }

    pub(super) fn prove_prefix(
        self,
        source: &[u8],
        available: usize,
    ) -> Option<StoredLiteralReplay> {
        if self.reader == LiteralReader::OptionalObject && source.starts_with(b"null") {
            return (available >= size_of::<&[u8]>()).then_some(StoredLiteralReplay::Direct);
        }
        if self.reader == LiteralReader::OutputScopes {
            return (available >= size_of::<&[u8]>() && source.starts_with(b"[]"))
                .then_some(StoredLiteralReplay::Local);
        }
        (self.scratch <= available as u64 && (self.read_tail)(source).is_some())
            .then_some(StoredLiteralReplay::Local)
    }

    fn proved_tail<'source>(&self, source: &'source [u8]) -> Option<&'source [u8]> {
        match self.reader {
            LiteralReader::PlainText => proved_text_tail(source),
            LiteralReader::OptionalPlainText => {
                if source.starts_with(b"null") {
                    source.get(4..)
                } else {
                    proved_text_tail(source)
                }
            }
            _ => (self.read_tail)(source),
        }
    }

    const fn proved_scratch(self) -> usize {
        match self.reader {
            LiteralReader::PlainText | LiteralReader::OptionalPlainText => {
                size_of::<(&[u8], usize, Option<&[u8]>)>()
            }
            _ => crate::codec::native_size(self.scratch),
        }
    }
}

pub(super) const fn object_workspace<const N: usize>(literals: &[StoredMemberLiteral; N]) -> u64 {
    let mut decoder = 0;
    let mut rest: &[StoredMemberLiteral] = literals;
    while let [literal, following @ ..] = rest {
        if literal.scratch > decoder {
            decoder = literal.scratch;
        }
        rest = following;
    }
    // The parent scanner remains live while the largest child scanner runs.
    decoder.saturating_add(
        (size_of::<core::iter::Enumerate<core::slice::Iter<'_, &str>>>()
            + size_of::<(&[u8], &[u8], &str, usize)>()
            + size_of::<Option<&[u8]>>()
            + size_of::<&[StoredMemberLiteral; N]>()) as u64,
    )
}

pub(super) fn object_tail<Root: StoredObjectModel<N>, const N: usize>(
    source: &[u8],
) -> Option<&[u8]> {
    let literals = Root::MEMBER_LITERALS?;
    declared_object_tail(source, &Root::MEMBERS, |slot, value| {
        (literals.get(slot)?.read_tail)(value)
    })
}

fn nested_object_tail<Root: StoredObjectModel<N>, const N: usize>(source: &[u8]) -> Option<&[u8]> {
    if !source.starts_with(Root::MEMBER_LITERAL_PREFIX)
        || !super::in_canonical_order(&Root::MEMBERS)
    {
        return None;
    }
    object_tail::<Root, N>(source)
}

fn optional_object_tail<Root: StoredObjectModel<N>, const N: usize>(
    source: &[u8],
) -> Option<&[u8]> {
    if let Some(tail) = source.strip_prefix(b"null") {
        return Some(tail);
    }
    (const { StoredMemberLiteral::object::<Root, N>() }.read_tail)(source)
}

fn compact_object_tail<Root: StoredObjectModel<N>, const N: usize>(source: &[u8]) -> Option<&[u8]> {
    if Root::MEMBER_LITERALS.is_none() || !source.starts_with(Root::MEMBER_LITERAL_PREFIX) {
        return None;
    }
    let mut remaining = source.strip_prefix(b"{")?;
    let mut slot = 0_u8;
    while usize::from(slot) < N {
        let value = {
            let names: &'static [&'static str; N] = &Root::MEMBERS;
            known_declared_member_value(remaining, names.get(usize::from(slot))?, slot == 0)?
        };
        // Only the ordinal remains live while the selected child parses.
        let read_tail = Root::MEMBER_LITERALS?.get(usize::from(slot))?.read_tail;
        remaining = read_tail(value)?;
        slot += 1;
    }
    remaining.strip_prefix(b"}")
}

pub(super) const fn compact_object_member_workspace<Root: StoredObjectModel<N>, const N: usize>()
-> usize {
    let naming = size_of::<(&[u8], &str, Option<&[u8]>, bool)>();
    let mut walking = naming;
    if let Some(literals) = Root::MEMBER_LITERALS {
        let mut rest: &[StoredMemberLiteral] = literals;
        while let [literal, following @ ..] = rest {
            let reading = literal.proved_scratch();
            if reading > walking {
                walking = reading;
            }
            rest = following;
        }
    }
    walking + size_of::<(u16, u16, u8, u8)>()
}

pub(super) const fn compact_object_pair_workspace<Root: StoredObjectModel<N>, const N: usize>()
-> usize {
    // The separator and name are consumed before the literal reader.
    let mut reading = size_of::<(&[u8], &str)>();
    if let Some(literals) = Root::MEMBER_LITERALS {
        let mut rest: &[StoredMemberLiteral] = literals;
        while let [literal, following @ ..] = rest {
            let bytes = match literal.reader {
                LiteralReader::PlainText | LiteralReader::OptionalPlainText => {
                    size_of::<(&[u8], u16, Option<&u8>)>()
                }
                _ => crate::codec::native_size(literal.scratch),
            };
            if bytes > reading {
                reading = bytes;
            }
            rest = following;
        }
    }
    reading + size_of::<(u16, u8, [u8; 2], Option<super::CompactStoredSpan>)>()
}

/// Selects two members in one walk under their original declaration.
#[expect(
    clippy::while_let_loop,
    reason = "the loop ends on several conditions of equal standing"
)]
#[expect(
    clippy::indexing_slicing,
    reason = "an ordinal stays below the member count checked at entry"
)]
pub(super) fn compact_object_pair<Root: StoredObjectModel<N>, const N: usize>(
    source: &[u8],
    [first, second]: [u8; 2],
) -> (&[u8], [Option<super::CompactStoredSpan>; 2]) {
    use super::StoredValueSpan;
    if usize::from(first.max(second)) >= N
        || !source.starts_with(Root::MEMBER_LITERAL_PREFIX)
        || !source.starts_with(b"{")
        || u16::try_from(source.len()).is_err()
    {
        return (source, [None, None]);
    }
    let mut cursor = 1_u16;
    let mut earlier = None;
    let mut ordinal = 0_u8;
    loop {
        let Some(remaining) = source.get(usize::from(cursor)..).and_then(|bytes| {
            if ordinal == 0 {
                Some(bytes)
            } else {
                bytes.strip_prefix(b",")
            }
        }) else {
            break;
        };
        let name = Root::MEMBERS[usize::from(ordinal)];
        let Some(value) = known_member_value_after_separator(remaining, name) else {
            break;
        };
        // The name cursor has been consumed and now holds the value start.
        let Ok(value_start) = u16::try_from(source.len() - value.len()) else {
            break;
        };
        cursor = value_start;
        let Some(tail) = Root::MEMBER_LITERALS
            .and_then(|literals| literals[usize::from(ordinal)].proved_tail(value))
        else {
            break;
        };
        let end = source.len() - tail.len();
        let Some(span) = super::CompactStoredSpan::from_bounds(usize::from(cursor), end) else {
            break;
        };
        let Ok(value_end) = u16::try_from(end) else {
            break;
        };
        cursor = value_end;
        if ordinal == first.max(second) {
            let selected = match first.cmp(&second) {
                std::cmp::Ordering::Less => [earlier, Some(span)],
                std::cmp::Ordering::Equal => [Some(span), Some(span)],
                std::cmp::Ordering::Greater => [Some(span), earlier],
            };
            return (source, selected);
        }
        if ordinal == first.min(second) {
            earlier = Some(span);
        }
        ordinal += 1;
    }
    let selected = if first < second {
        [earlier, None]
    } else {
        [None, earlier]
    };
    (source, selected)
}

/// Locates a single value in a complete, already proved compact object.
pub(super) fn compact_object_member_span<Root: StoredObjectModel<N>, const N: usize>(
    source: &[u8],
    wanted: u8,
) -> Option<super::CompactStoredSpan> {
    use super::StoredValueSpan;

    if usize::from(wanted) >= N || !source.starts_with(Root::MEMBER_LITERAL_PREFIX) {
        return None;
    }
    let extent = u16::try_from(source.len()).ok()?;
    let mut remaining = source.strip_prefix(b"{")?;
    for slot in 0..=wanted {
        let ordinal = usize::from(slot);
        let name = *Root::MEMBERS.get(ordinal)?;
        let value = known_declared_member_value(remaining, name, slot == 0)?;
        let literal = Root::MEMBER_LITERALS?.get(ordinal)?;
        let start = extent.checked_sub(u16::try_from(value.len()).ok()?)?;
        remaining = literal.proved_tail(value)?;
        if slot == wanted {
            let end = extent.checked_sub(u16::try_from(remaining.len()).ok()?)?;
            return super::CompactStoredSpan::from_bounds(usize::from(start), usize::from(end));
        }
    }
    None
}

fn proved_text_tail(source: &[u8]) -> Option<&[u8]> {
    let body = source.strip_prefix(b"\"")?;
    let mut index = 0_u16;
    loop {
        match body.get(usize::from(index)).copied()? {
            b'"' => return body.get(usize::from(index) + 1..),
            b'\\' | 0..=0x1f => return None,
            _ => index = index.checked_add(1)?,
        }
    }
}

const fn ascii_names_in_order(names: &[&str]) -> bool {
    let mut rest = names;
    let mut earlier: Option<&[u8]> = None;
    while let [name, following @ ..] = rest {
        let name = name.as_bytes();
        let mut spelling = name;
        while let [byte, unread @ ..] = spelling {
            if !matches!(*byte, b' '..=b'~') || matches!(*byte, b'"' | b'\\') {
                return false;
            }
            spelling = unread;
        }
        if let Some(earlier) = earlier
            && !ascii_name_precedes(earlier, name)
        {
            return false;
        }
        earlier = Some(name);
        rest = following;
    }
    true
}

const fn ascii_name_precedes(first: &[u8], second: &[u8]) -> bool {
    let (mut left, mut right) = (first, second);
    while let ([ahead, left_rest @ ..], [behind, right_rest @ ..]) = (left, right) {
        if *ahead != *behind {
            return *ahead < *behind;
        }
        left = left_rest;
        right = right_rest;
    }
    left.len() < right.len()
}

pub(super) fn declared_object_tail<'source, const N: usize>(
    source: &'source [u8],
    names: &[&str; N],
    mut read_member: impl FnMut(usize, &'source [u8]) -> Option<&'source [u8]>,
) -> Option<&'source [u8]> {
    let mut rest = source.strip_prefix(b"{")?;
    for (index, name) in names.iter().enumerate() {
        rest = declared_member_value(rest, name, index == 0)?;
        rest = read_member(index, rest)?;
    }
    rest.strip_prefix(b"}")
}

pub(super) fn declared_member_value<'source>(
    source: &'source [u8],
    name: &str,
    first: bool,
) -> Option<&'source [u8]> {
    if !plain_member_name(name) {
        return None;
    }
    known_declared_member_value(source, name, first)
}

pub(super) const fn member_names_are_plain(mut names: &[&str]) -> bool {
    while let [name, remaining @ ..] = names {
        if !plain_member_name(name) {
            return false;
        }
        names = remaining;
    }
    true
}

const fn plain_member_name(name: &str) -> bool {
    let mut bytes = name.as_bytes();
    while let [byte, remaining @ ..] = bytes {
        if *byte < b' ' || matches!(*byte, b'"' | b'\\') {
            return false;
        }
        bytes = remaining;
    }
    true
}

fn known_declared_member_value<'source>(
    source: &'source [u8],
    name: &str,
    first: bool,
) -> Option<&'source [u8]> {
    let source = if first {
        source
    } else {
        source.strip_prefix(b",")?
    };
    known_member_value_after_separator(source, name)
}

pub(super) fn known_member_value_after_separator<'source>(
    source: &'source [u8],
    name: &str,
) -> Option<&'source [u8]> {
    source
        .strip_prefix(b"\"")?
        .strip_prefix(name.as_bytes())?
        .strip_prefix(b"\":")
}

fn empty_array_tail(source: &[u8]) -> Option<&[u8]> {
    source.strip_prefix(b"[]")
}

pub(super) fn image_stage_tail(source: &[u8]) -> Option<&[u8]> {
    source
        .strip_prefix(br#""file_image""#)
        .or_else(|| source.strip_prefix(br#""runtime_image""#))
}

fn sha256_tail(source: &[u8]) -> Option<&[u8]> {
    source.get(sha256_literal(source)?.len()..)
}

fn u32_tail(source: &[u8]) -> Option<&[u8]> {
    let (value, tail) = read_canonical_unsigned_value(source)?;
    u32::try_from(value).is_ok().then_some(tail)
}

pub(super) fn u32_literal(source: &[u8]) -> Option<&[u8]> {
    let tail = u32_tail(source)?;
    source.get(..source.len() - tail.len())
}

fn bounded_text_tail<K: TextKind>(source: &[u8]) -> Option<&[u8]> {
    let body = source.strip_prefix(b"\"")?;
    let mut end = 0;
    while end <= K::MAX_BYTES {
        match body.get(end).copied()? {
            b'"' => {
                let (payload, tail) = body.split_at(end);
                let tail = tail.get(1..)?;
                let text = std::str::from_utf8(payload).ok()?;
                return accepts_plain_text::<K>(text).then_some(tail);
            }
            b'\\' | 0..=0x1f => return None,
            _ => end += 1,
        }
    }
    None
}

fn optional_bounded_text_tail<K: TextKind>(source: &[u8]) -> Option<&[u8]> {
    if let Some(tail) = source.strip_prefix(b"null") {
        return Some(tail);
    }
    bounded_text_tail::<K>(source)
}

pub(super) fn sha256_literal(bytes: &[u8]) -> Option<&[u8]> {
    let literal = bytes.first_chunk()?;
    is_sha256_literal(literal).then_some(literal.as_slice())
}

pub(super) fn is_sha256_literal(literal: &[u8; SHA256_HEX_CHARS + 2]) -> bool {
    let [b'"', digits @ .., b'"'] = literal else {
        return false;
    };
    digits
        .iter()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
}

pub(super) const fn enum_text_workspace<T>() -> usize {
    size_of::<std::slice::Iter<'_, T>>()
        + size_of::<Option<(T, &[u8])>>()
        + size_of::<(&[u8], &[T], fn(T) -> &'static str)>()
}

pub(super) fn read_enum_text<'source, T: Copy>(
    bytes: &'source [u8],
    values: &[T],
    name: fn(T) -> &'static str,
) -> Option<(T, &'source [u8])> {
    let text = bytes.strip_prefix(b"\"")?;
    values.iter().copied().find_map(|value| {
        let tail = text
            .strip_prefix(name(value).as_bytes())?
            .strip_prefix(b"\"")?;
        Some((value, tail))
    })
}

pub(super) fn bounded_text_literal<K: TextKind>(source: &[u8]) -> Option<&[u8]> {
    let tail = bounded_text_tail::<K>(source)?;
    source.get(..source.len() - tail.len())
}
