use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use super::InputIdentityHasher;
use super::constants::{SHA256_DIGEST_BYTES, SHA256_HEX_CHARS};
use super::error::InputIdentityParseError;

/// Identity of an input binary: the SHA-256 digest of its bytes.
///
/// Written and read as 64 lowercase hexadecimal characters.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct InputIdentity([u8; SHA256_DIGEST_BYTES]);

impl InputIdentity {
    /// Identity of the given content.
    #[must_use]
    pub fn of_content(content: &[u8]) -> Self {
        let mut hash = InputIdentityHasher::new();
        hash.update(content);
        hash.finish()
    }

    /// Identity with the given digest.
    #[must_use]
    pub const fn from_digest(digest: [u8; SHA256_DIGEST_BYTES]) -> Self {
        Self(digest)
    }

    /// The SHA-256 digest.
    #[must_use]
    pub const fn digest(&self) -> &[u8; SHA256_DIGEST_BYTES] {
        &self.0
    }
}

impl fmt::Display for InputIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.with_hexadecimal_text(|text| formatter.write_str(text))
    }
}

impl Serialize for InputIdentity {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.with_hexadecimal_text(|text| serializer.serialize_str(text))
    }
}

impl fmt::Debug for InputIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "InputIdentity({self})")
    }
}

impl FromStr for InputIdentity {
    type Err = InputIdentityParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.len() != SHA256_HEX_CHARS {
            return Err(InputIdentityParseError::WrongLength {
                expected: SHA256_HEX_CHARS,
                actual: text.len(),
            });
        }
        let mut digest = [0_u8; SHA256_DIGEST_BYTES];
        base16ct::lower::decode(text, &mut digest)
            .map_err(|_| InputIdentityParseError::NotLowercaseHexadecimal)?;
        Ok(Self(digest))
    }
}

impl TryFrom<String> for InputIdentity {
    type Error = InputIdentityParseError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<InputIdentity> for String {
    fn from(identity: InputIdentity) -> Self {
        identity.to_string()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{InputIdentity, InputIdentityParseError};

    const EMPTY_INPUT_SHA256: &str =
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    const TWO_BLOCK_MESSAGE: &[u8] = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    const TWO_BLOCK_MESSAGE_SHA256: &str =
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1";

    #[test]
    fn the_identity_of_empty_content_is_the_standard_sha256_vector() {
        assert_eq!(
            InputIdentity::of_content(b"").to_string(),
            EMPTY_INPUT_SHA256
        );
    }

    #[test]
    fn the_identity_of_abc_is_the_standard_sha256_vector() {
        assert_eq!(InputIdentity::of_content(b"abc").to_string(), ABC_SHA256);
    }

    #[test]
    fn the_identity_of_the_two_block_message_is_the_standard_sha256_vector() {
        assert_eq!(
            InputIdentity::of_content(TWO_BLOCK_MESSAGE).to_string(),
            TWO_BLOCK_MESSAGE_SHA256
        );
    }

    #[test]
    fn a_lowercase_hexadecimal_text_parses_to_the_identity_it_names() {
        let parsed: InputIdentity = ABC_SHA256.parse().unwrap();
        assert_eq!(parsed, InputIdentity::of_content(b"abc"));
    }

    #[test]
    fn a_text_of_the_wrong_length_is_refused_with_its_length() {
        assert_eq!(
            "abcd".parse::<InputIdentity>(),
            Err(InputIdentityParseError::WrongLength {
                expected: 64,
                actual: 4
            })
        );
    }

    #[test]
    fn an_uppercase_text_is_refused() {
        let uppercase = ABC_SHA256.to_uppercase();
        assert_eq!(
            uppercase.parse::<InputIdentity>(),
            Err(InputIdentityParseError::NotLowercaseHexadecimal)
        );
    }

    #[test]
    fn a_text_with_a_non_hexadecimal_character_is_refused() {
        let mut text = ABC_SHA256.to_owned();
        text.replace_range(0..1, "g");
        assert_eq!(
            text.parse::<InputIdentity>(),
            Err(InputIdentityParseError::NotLowercaseHexadecimal)
        );
    }

    #[test]
    fn serialises_as_its_hexadecimal_string() {
        let json = serde_json::to_string(&InputIdentity::of_content(b"abc")).unwrap();
        assert_eq!(json, format!("\"{ABC_SHA256}\""));
    }

    #[test]
    fn deserialisation_refuses_a_malformed_identity() {
        assert!(serde_json::from_str::<InputIdentity>("\"abcd\"").is_err());
    }

    proptest! {
        #[test]
        fn the_hexadecimal_form_parses_back_to_the_same_identity(digest in any::<[u8; 32]>()) {
            let identity = InputIdentity::from_digest(digest);
            prop_assert_eq!(identity.to_string().parse::<InputIdentity>(), Ok(identity));
        }
    }
}
