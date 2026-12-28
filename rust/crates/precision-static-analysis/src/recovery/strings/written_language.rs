use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use encoding_rs::{BIG5, EUC_KR, Encoding, GBK, SHIFT_JIS};
use unicode_general_category::{GeneralCategory, get_general_category};
use unicode_script::{Script, UnicodeScript};

/// Lead and trail bytes of the characters a double-byte encoding took from its national standard.
#[derive(Debug)]
struct StandardArea {
    lead: RangeInclusive<u8>,
    trail: RangeInclusive<u8>,
}

/// Ideographs or syllables one language has in ordinary use, as an encoding of that language lists them.
///
/// These scripts hold a third of all two-byte values, so their name alone tells nothing from numbers.
#[derive(Debug)]
struct Repertoire {
    encoding: &'static Encoding,
    /// The part in ordinary use, for an encoding whose vendor extensions cover nearly every ideograph.
    standard_area: Option<StandardArea>,
}

/// Japanese, simplified Chinese, Korean and traditional Chinese.
const IDEOGRAPHIC: [Repertoire; 4] = [
    Repertoire {
        encoding: SHIFT_JIS,
        standard_area: None,
    },
    // GB 2312, the first two-byte area of GBK.
    Repertoire {
        encoding: GBK,
        standard_area: Some(StandardArea {
            lead: 0xa1..=0xf7,
            trail: 0xa1..=0xfe,
        }),
    },
    // KS X 1001, without the syllables of the unified Hangul code.
    Repertoire {
        encoding: EUC_KR,
        standard_area: Some(StandardArea {
            lead: 0xa1..=0xfe,
            trail: 0xa1..=0xfe,
        }),
    },
    // Symbols and the first level of Big5.
    Repertoire {
        encoding: BIG5,
        standard_area: Some(StandardArea {
            lead: 0xa1..=0xc6,
            trail: 0x40..=0xfe,
        }),
    },
];

/// Scripts of the languages written today, as Unicode Standard Annex 31 recommends them for identifiers.
///
/// The East Asian ones and Latin have rules of their own.
const ALPHABETS: [Script; 24] = [
    Script::Arabic,
    Script::Armenian,
    Script::Bengali,
    Script::Cyrillic,
    Script::Devanagari,
    Script::Ethiopic,
    Script::Georgian,
    Script::Greek,
    Script::Gujarati,
    Script::Gurmukhi,
    Script::Hebrew,
    Script::Kannada,
    Script::Khmer,
    Script::Lao,
    Script::Malayalam,
    Script::Myanmar,
    Script::Oriya,
    Script::Sinhala,
    Script::Tamil,
    Script::Telugu,
    Script::Thaana,
    Script::Thai,
    Script::Tibetan,
    Script::Latin,
];

/// Scripts that the East Asian languages mix.
const EAST_ASIAN: [Script; 5] = [
    Script::Han,
    Script::Hiragana,
    Script::Katakana,
    Script::Hangul,
    Script::Bopomofo,
];

/// Whether `text` reads as the writing of one language.
///
/// Its letters belong to one script, with basic Latin ones beside it, or to those the East Asian languages mix.
/// Marks, numbers and symbols are shared between languages, so they decide nothing.
/// A text without a letter is made of ASCII characters for the most part, as a date or a price is.
/// Bytes that are no text mix the scripts of the whole code space.
pub(super) fn is_written_language(text: &str) -> bool {
    let mut letters = String::new();
    for character in text.chars() {
        match get_general_category(character) {
            GeneralCategory::Unassigned
            | GeneralCategory::PrivateUse
            | GeneralCategory::Surrogate => return false,
            GeneralCategory::UppercaseLetter
            | GeneralCategory::LowercaseLetter
            | GeneralCategory::TitlecaseLetter
            | GeneralCategory::ModifierLetter
            | GeneralCategory::OtherLetter
            | GeneralCategory::NonspacingMark
            | GeneralCategory::SpacingMark => letters.push(character),
            _ => {}
        }
    }
    if letters.is_empty() {
        let ascii = text.bytes().filter(u8::is_ascii).count();
        return ascii
            > text
                .chars()
                .filter(|character| !character.is_ascii())
                .count();
    }
    let has_basic_letter = letters.bytes().any(|byte| byte.is_ascii_alphabetic());
    let mut scripts: BTreeSet<_> = letters
        .chars()
        .filter(|letter| !letter.is_ascii())
        .map(|letter| letter.script())
        .filter(|script| !matches!(script, Script::Common | Script::Inherited))
        .map(Script::full_name)
        .collect();
    let is_only = |allowed: &[Script]| {
        scripts
            .iter()
            .all(|script| allowed.iter().any(|allowed| allowed.full_name() == *script))
    };
    if is_only(&EAST_ASIAN) {
        return scripts.is_empty() && has_basic_letter
            || !scripts.is_empty()
                && IDEOGRAPHIC
                    .iter()
                    .any(|repertoire| repertoire.holds(&letters));
    }
    let is_known = is_only(&ALPHABETS);
    // A language in Latin letters uses basic ones beside those of its own.
    let uses_latin = scripts.remove(Script::Latin.full_name());
    is_known && scripts.len() <= 1 && (!uses_latin || has_basic_letter)
}

/// Whether most characters of `text` are letters outside the basic Latin ones.
pub(super) fn is_mostly_its_own_letters(text: &str) -> bool {
    let is_own_letter = |character: &char| {
        !character.is_ascii()
            && character.is_alphabetic()
            && !matches!(
                character.script(),
                Script::Common | Script::Inherited | Script::Unknown
            )
    };
    text.chars().filter(is_own_letter).count() * 2 > text.chars().count()
}

/// Whether every character of `text` is a kana or one of the marks written with them.
///
/// Both bytes of such a character are often printable, so the same bytes read as a single-byte text too.
/// Every second byte of that text would then be the digit zero, which no language does.
pub(super) fn is_kana(text: &str) -> bool {
    text.chars().all(|character| {
        matches!(character.script(), Script::Hiragana | Script::Katakana)
            || character == PROLONGED_SOUND
    })
}

/// Mark of a long vowel, shared by the two kana scripts.
const PROLONGED_SOUND: char = '\u{30fc}';

impl Repertoire {
    fn holds(&self, text: &str) -> bool {
        let (encoded, _, unmappable) = self.encoding.encode(text);
        if unmappable {
            return false;
        }
        let Some(area) = &self.standard_area else {
            return true;
        };
        let mut bytes = encoded.iter();
        while let Some(lead) = bytes.next() {
            if lead.is_ascii() {
                continue;
            }
            let Some(trail) = bytes.next() else {
                return false;
            };
            if !area.lead.contains(lead) || !area.trail.contains(trail) {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{is_kana, is_written_language};

    #[test]
    fn the_writing_of_each_language_is_recognized() {
        for (language, text) in [
            ("English", "Configuration"),
            ("German", "Einstellungen \u{e4}ndern"),
            (
                "Russian",
                "\u{41d}\u{430}\u{441}\u{442}\u{440}\u{43e}\u{439}\u{43a}\u{438}",
            ),
            (
                "Greek",
                "\u{3c1}\u{3c5}\u{3b8}\u{3bc}\u{3af}\u{3c3}\u{3b5}\u{3b9}\u{3c2}",
            ),
            (
                "Japanese",
                "\u{8a2d}\u{5b9a}\u{3092}\u{4fdd}\u{5b58}\u{3057}\u{307e}\u{3059}",
            ),
            ("simplified Chinese", "\u{4fdd}\u{5b58}\u{8bbe}\u{7f6e}"),
            ("traditional Chinese", "\u{5132}\u{5b58}\u{8a2d}\u{5b9a}"),
            ("Korean", "\u{c124}\u{c815} \u{c800}\u{c7a5}"),
            (
                "Japanese with a name",
                "\u{a9} SAMPLE \u{8a2d}\u{5b9a} \u{2122}",
            ),
            ("Vietnamese", "Thi\u{1ebf}t l\u{1ead}p c\u{1ea5}u h\u{ec}nh"),
            (
                "Romanian",
                "\u{218}terge set\u{103}rile \u{219}i ie\u{219}i",
            ),
            ("Welsh", "D\u{175}r a th\u{177}"),
            ("Maltese", "I\u{121}bor il-\u{127}o\u{121}\u{121}ija"),
            ("Esperanto", "\u{108}esigi la agordojn \u{109}iam"),
            ("Azerbaijani", "T\u{259}nziml\u{259}m\u{259}l\u{259}r"),
            (
                "Kazakh",
                "\u{431}\u{430}\u{43f}\u{442}\u{430}\u{443}\u{43b}\u{430}\u{440}\u{434}\u{44b} \u{441}\u{430}\u{49b}\u{442}\u{430}\u{443}",
            ),
            (
                "Persian",
                "\u{62a}\u{646}\u{638}\u{6cc}\u{645}\u{627}\u{62a} \u{67e}\u{6cc}\u{634}",
            ),
            (
                "Urdu",
                "\u{62a}\u{631}\u{62a}\u{6cc}\u{628}\u{627}\u{62a} \u{6a9}\u{6d2}",
            ),
            (
                "Hindi",
                "\u{938}\u{947}\u{91f}\u{93f}\u{902}\u{917} \u{938}\u{939}\u{947}\u{91c}\u{947}\u{902}",
            ),
            ("Bengali", "\u{9b8}\u{9c7}\u{99f}\u{9bf}\u{982}\u{9b8}"),
            (
                "Tamil",
                "\u{b85}\u{bae}\u{bc8}\u{baa}\u{bcd}\u{baa}\u{bc1}\u{b95}\u{bb3}\u{bcd}",
            ),
            (
                "Georgian",
                "\u{10de}\u{10d0}\u{10e0}\u{10d0}\u{10db}\u{10d4}\u{10e2}\u{10e0}\u{10d4}\u{10d1}\u{10d8}",
            ),
            (
                "Armenian",
                "\u{53f}\u{561}\u{580}\u{563}\u{561}\u{57e}\u{578}\u{580}\u{578}\u{582}\u{574}",
            ),
            ("Amharic", "\u{1245}\u{1295}\u{1265}\u{122e}\u{127d}"),
            (
                "Khmer",
                "\u{1780}\u{17b6}\u{179a}\u{1780}\u{17c6}\u{178e}\u{178f}\u{17cb}",
            ),
            (
                "Russian with a name",
                "\u{418}\u{433}\u{440}\u{430} Example 3",
            ),
            ("a date", "\u{a9} 2004-2005"),
            ("a price", "49,99 \u{20ac}"),
        ] {
            assert!(is_written_language(text), "{language}: {text}");
        }
    }

    #[test]
    fn numbers_read_as_characters_are_no_language() {
        for words in [
            // Three floating-point numbers: 170.7, 1573.6 and 2.7.
            [0xb333_u16, 0x432a, 0xb333, 0x44c4, 0xcccd, 0x402c],
            // Import name addresses below 0x0039ffff.
            [0x8dba, 0x39, 0x8db2, 0x39, 0x8dae, 0x39],
            // Machine code.
            [0x8b55, 0x83ec, 0xf8e4, 0xec83, 0x5308, 0x8b56],
        ] {
            let text = String::from_utf16_lossy(&words);
            assert!(!is_written_language(&text), "{text}");
        }
        // Small numbers, one byte each.
        assert!(!is_written_language("\u{101}\u{101}\u{101}\u{100}"));
        assert!(!is_written_language("\u{25a0}\u{25a0}\u{25a0}\u{25a0}"));
    }

    #[test]
    fn two_alphabets_beside_each_other_are_no_language() {
        assert!(!is_written_language("\u{41d}\u{3c1}\u{41d}\u{3c1}"));
        assert!(!is_written_language("\u{41d}\u{8a2d}\u{5b9a}"));
    }

    #[test]
    fn only_kana_and_their_long_vowel_mark_are_kana() {
        assert!(is_kana("\u{304a}\u{3057}\u{307e}\u{3044}"));
        assert!(is_kana("\u{30bb}\u{30fc}\u{30d6}"));
        assert!(!is_kana("\u{8a2d}\u{5b9a}\u{3092}"));
        assert!(!is_kana("Save"));
    }
}
