//! The name git writes on the disk for a name it records, which is bytes and need not be text.

use std::ffi::OsString;

use gix::bstr::BStr;

/// The name git makes on this system of the bytes `name`.
#[cfg(unix)]
pub(super) fn disk_name(name: &BStr) -> OsString {
    use std::os::unix::ffi::OsStringExt;

    OsString::from_vec(name.to_vec())
}

/// The name git makes on this system of the bytes `name`.
#[cfg(windows)]
pub(super) fn disk_name(name: &BStr) -> OsString {
    use std::os::windows::ffi::OsStringExt;

    OsString::from_wide(&units_of_git_for_windows(name))
}

/// The UTF-16 git for Windows makes of the bytes of a name.
///
/// A sequence of UTF-8 is its character, a surrogate spelled in UTF-8 included.
/// Any other byte from `0xA0` up is the character of Latin-1 with that value.
/// A byte below that is written as its two hexadecimal digits.
#[cfg(any(windows, test))]
fn units_of_git_for_windows(name: &[u8]) -> Vec<u16> {
    let mut units = Vec::with_capacity(name.len());
    let mut rest = name;
    while let Some((&first, after)) = rest.split_first() {
        let (read, code) = decoded(first, after);
        match code {
            Some(code) => match u16::try_from(code) {
                Ok(unit) => units.push(unit),
                Err(_) => units.extend(char::from_u32(code).map_or_else(Vec::new, |character| {
                    character.encode_utf16(&mut [0; 2]).to_vec()
                })),
            },
            None if first >= LATIN_1_FROM => units.push(u16::from(first)),
            None => units.extend([first >> 4, first & 0x0f].map(hexadecimal_digit)),
        }
        rest = after.get(read..).unwrap_or_default();
    }
    units
}

/// Lowest byte git for Windows reads as Latin-1 when it starts no sequence of UTF-8.
#[cfg(any(windows, test))]
const LATIN_1_FROM: u8 = 0xa0;

#[cfg(any(windows, test))]
fn hexadecimal_digit(value: u8) -> u16 {
    char::from_digit(u32::from(value), 16)
        .map_or(0, |digit| u16::from(u8::try_from(digit).unwrap_or(0)))
}

/// The character of the sequence that starts at `first`, and how many bytes of `after` it takes.
/// No character for a byte that is one byte of nothing.
#[cfg(any(windows, test))]
fn decoded(first: u8, after: &[u8]) -> (usize, Option<u32>) {
    let continuation = |index: usize| {
        after
            .get(index)
            .filter(|&&byte| byte & 0xc0 == 0x80)
            .map(|&byte| u32::from(byte & 0x3f))
    };
    let sequence = match first {
        0x00..=0x7f => Some((0, u32::from(first))),
        0xc2..=0xdf => continuation(0).map(|second| (1, (u32::from(first & 0x1f) << 6) | second)),
        0xe0..=0xef => continuation(0)
            .zip(continuation(1))
            .map(|(second, third)| (2, (u32::from(first & 0x0f) << 12) | (second << 6) | third))
            .filter(|&(_, code)| code >= 0x800),
        0xf0..=0xf4 => continuation(0)
            .zip(continuation(1))
            .zip(continuation(2))
            .map(|((second, third), fourth)| {
                (
                    3,
                    (u32::from(first & 0x07) << 18) | (second << 12) | (third << 6) | fourth,
                )
            })
            .filter(|&(_, code)| (0x1_0000..=0x10_ffff).contains(&code)),
        _ => None,
    };
    sequence.map_or((0, None), |(read, code)| (read, Some(code)))
}

#[cfg(test)]
mod tests {
    use super::units_of_git_for_windows;

    fn written(name: &[u8]) -> String {
        String::from_utf16(&units_of_git_for_windows(name)).unwrap()
    }

    #[test]
    fn bytes_that_are_no_text_are_written_as_git_for_windows_writes_them() {
        assert_eq!(written(b"caf\xe9"), "café");
        assert_eq!(written(b"caf\xc3\xa9"), "café");
        assert_eq!(written(b"\xa0x"), "\u{a0}x");
        assert_eq!(written(b"a\x80\x9fz"), "a809fz");
        assert_eq!(written(b"\xc3"), "Ã");
        assert_eq!(written(b"\xf0\x9f\x98\x80"), "😀");
        assert_eq!(written(b".precision"), ".precision");
    }
}
