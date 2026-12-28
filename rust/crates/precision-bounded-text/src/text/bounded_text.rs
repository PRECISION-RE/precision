use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use serde::{Deserialize, Serialize};

use super::error::TextValueError;
use super::text_kind::TextKind;
use super::validation::validated_text;

#[cfg(test)]
mod string_borrow_probe;

mod copy_error;
mod source_model;
mod wire_value;

pub use copy_error::BoundedTextCopyError;

/// Text value of one kind, validated once at construction.
///
/// Serialised as the plain text; deserialisation applies the same validation.
#[derive(Deserialize)]
#[serde(try_from = "String", bound = "K: TextKind")]
pub struct BoundedText<K: TextKind> {
    text: String,
    kind: PhantomData<fn() -> K>,
}

impl<K: TextKind> BoundedText<K> {
    /// Text made of `text`.
    ///
    /// # Errors
    ///
    /// [`TextValueError`] naming the value when `text` is empty, too long or holds a refused character.
    pub fn new(text: impl Into<String>) -> Result<Self, TextValueError> {
        validated_text::<K>(text.into()).map(|text| Self {
            text,
            kind: PhantomData,
        })
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Copies validated text with a checkpoint for each Unicode scalar.
    ///
    /// The caller admits the returned string backing before this call.
    ///
    /// # Errors
    /// Original checkpoint or backing allocation refusal.
    pub fn copy_checked<E: std::error::Error + 'static>(
        &self,
        checkpoint: &mut (impl FnMut() -> Result<(), E> + ?Sized),
    ) -> Result<Self, BoundedTextCopyError<E>> {
        checkpoint().map_err(BoundedTextCopyError::Stopped)?;
        let mut text = String::new();
        text.try_reserve_exact(self.text.len())
            .map_err(BoundedTextCopyError::Allocation)?;
        for character in self.text.chars() {
            checkpoint().map_err(BoundedTextCopyError::Stopped)?;
            text.push(character);
        }
        Ok(Self {
            text,
            kind: PhantomData,
        })
    }

    /// Compares the canonical text bytes with the original checkpoint.
    ///
    /// # Errors
    /// Original checkpoint refusal.
    pub fn compare_checked<E>(
        &self,
        other: &Self,
        checkpoint: &mut (impl FnMut() -> Result<(), E> + ?Sized),
    ) -> Result<std::cmp::Ordering, E> {
        checkpoint()?;
        let mut left = self.text.bytes();
        let mut right = other.text.bytes();
        loop {
            checkpoint()?;
            match (left.next(), right.next()) {
                (Some(left), Some(right)) if left != right => return Ok(left.cmp(&right)),
                (Some(_), Some(_)) => {}
                (None, Some(_)) => return Ok(std::cmp::Ordering::Less),
                (Some(_), None) => return Ok(std::cmp::Ordering::Greater),
                (None, None) => return Ok(std::cmp::Ordering::Equal),
            }
        }
    }
}

impl<K: TextKind> Clone for BoundedText<K> {
    fn clone(&self) -> Self {
        Self {
            text: self.text.clone(),
            kind: PhantomData,
        }
    }
}

impl<K: TextKind> Serialize for BoundedText<K> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<K: TextKind> PartialEq for BoundedText<K> {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl<K: TextKind> Eq for BoundedText<K> {}

impl<K: TextKind> PartialOrd for BoundedText<K> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<K: TextKind> Ord for BoundedText<K> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.text.cmp(&other.text)
    }
}

impl<K: TextKind> Hash for BoundedText<K> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.text.hash(state);
    }
}

impl<K: TextKind> fmt::Debug for BoundedText<K> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}({:?})", K::LABEL, self.text)
    }
}

impl<K: TextKind> fmt::Display for BoundedText<K> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text)
    }
}

impl<K: TextKind> TryFrom<String> for BoundedText<K> {
    type Error = TextValueError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(text)
    }
}

impl<K: TextKind> std::str::FromStr for BoundedText<K> {
    type Err = TextValueError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::new(text)
    }
}

impl<K: TextKind> From<BoundedText<K>> for String {
    fn from(text: BoundedText<K>) -> Self {
        text.text
    }
}

#[cfg(test)]
mod tests {
    use super::{BoundedText, TextKind, TextValueError};
    use crate::text::TextShape;

    struct Short;

    #[derive(Debug, thiserror::Error)]
    #[error("checkpoint stopped")]
    struct Stop;

    #[test]
    fn checked_copy_and_comparison_preserve_text_and_original_stop() {
        let texts = [
            BoundedText::<Short>::new("a").unwrap(),
            BoundedText::<Short>::new("aé").unwrap(),
            BoundedText::<Short>::new("z").unwrap(),
        ];
        for left in &texts {
            assert_eq!(left.copy_checked(&mut || Ok::<_, Stop>(())).unwrap(), *left);
            for right in &texts {
                assert_eq!(
                    left.compare_checked(right, &mut || Ok::<_, Stop>(()))
                        .unwrap(),
                    left.cmp(right)
                );
            }
        }
        let mut checks = 0;
        let stopped = texts[1].copy_checked(&mut || {
            checks += 1;
            if checks == 3 { Err(Stop) } else { Ok(()) }
        });
        assert!(matches!(
            stopped,
            Err(super::BoundedTextCopyError::Stopped(Stop))
        ));
        assert_eq!(checks, 3);
        let mut checks = 0;
        let stopped = texts[1].compare_checked(&texts[1], &mut || {
            checks += 1;
            if checks == 3 { Err(Stop) } else { Ok(()) }
        });
        assert!(matches!(stopped, Err(Stop)));
        assert_eq!(checks, 3);
    }

    impl TextKind for Short {
        const LABEL: &'static str = "short";
        const MAX_BYTES: usize = 4;
        const SHAPE: TextShape = TextShape::SingleLine;
    }

    type ShortText = BoundedText<Short>;

    #[test]
    fn standard_parsing_applies_the_same_admission_as_construction() {
        assert_eq!("ab".parse::<ShortText>().unwrap().as_str(), "ab");
        for text in ["", "too long", "line\nbreak", " padded"] {
            assert_eq!(text.parse::<ShortText>(), ShortText::new(text));
        }
    }

    #[test]
    fn a_valid_text_is_kept_and_displayed_unchanged() {
        let text = ShortText::new("ab c").unwrap();
        assert_eq!(text.as_str(), "ab c");
        assert_eq!(text.to_string(), "ab c");
    }

    #[test]
    fn an_invalid_text_is_refused_with_the_label_of_the_kind() {
        assert_eq!(
            ShortText::new("toolong").unwrap_err(),
            TextValueError::TooLong {
                label: "short".into(),
                max_bytes: 4,
                actual_bytes: 7
            }
        );
    }

    #[test]
    fn serialises_as_the_plain_text() {
        assert_eq!(
            serde_json::to_string(&ShortText::new("ab").unwrap()).unwrap(),
            "\"ab\""
        );
    }

    #[test]
    fn serialization_borrows_the_original_string_at_the_actual_json_writer() {
        let text = ShortText::new("abcd").unwrap();
        serde_json::to_writer(
            super::string_borrow_probe::StringBorrowProbe(text.as_str()),
            &text,
        )
        .unwrap();
    }

    #[test]
    fn deserialisation_applies_the_validation() {
        assert_eq!(
            serde_json::from_str::<ShortText>("\"ab\"")
                .unwrap()
                .as_str(),
            "ab"
        );
        assert!(serde_json::from_str::<ShortText>("\"\"").is_err());
        assert!(serde_json::from_str::<ShortText>("\"abcde\"").is_err());
    }

    #[test]
    fn two_texts_with_the_same_content_are_equal_and_ordered_by_content() {
        assert_eq!(ShortText::new("ab").unwrap(), ShortText::new("ab").unwrap());
        assert!(ShortText::new("ab").unwrap() < ShortText::new("ac").unwrap());
    }
}
