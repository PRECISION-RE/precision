use std::fmt;

use serde::{Deserialize, Serialize};

use super::random::random_hex;
use crate::constants::{
    ENDPOINT_NAME_PREFIX, ENDPOINT_NAME_RANDOM_BYTES, MAX_ENDPOINT_NAME_CHARACTERS,
};
use crate::error::{EndpointNameError, TransportError};

/// The name of the endpoint of one run of the daemon: a fixed prefix and bytes drawn at random.
///
/// A name read from a record is checked before it is used to build a pipe name or a socket path, so a record
/// cannot steer the client to another place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct EndpointName(String);

impl EndpointName {
    /// A fresh name, unpredictable to every other process.
    ///
    /// # Errors
    ///
    /// [`TransportError::Random`] when the system gives no random bytes.
    pub fn generate() -> Result<Self, TransportError> {
        Ok(Self(format!(
            "{ENDPOINT_NAME_PREFIX}{}",
            random_hex(ENDPOINT_NAME_RANDOM_BYTES)?
        )))
    }

    /// The name `text`, when it is one this program creates.
    ///
    /// # Errors
    ///
    /// [`EndpointNameError`] for a wrong prefix, length or random-part character.
    pub fn parse(text: &str) -> Result<Self, EndpointNameError> {
        let random =
            text.strip_prefix(ENDPOINT_NAME_PREFIX)
                .ok_or(EndpointNameError::MissingPrefix {
                    prefix: ENDPOINT_NAME_PREFIX,
                })?;
        if text.chars().count() > MAX_ENDPOINT_NAME_CHARACTERS {
            return Err(EndpointNameError::TooLong {
                limit: MAX_ENDPOINT_NAME_CHARACTERS,
            });
        }
        if random.is_empty() {
            return Err(EndpointNameError::EmptyRandomPart);
        }
        if let Some(character) = random
            .chars()
            .find(|character| !character.is_ascii_lowercase() && !character.is_ascii_digit())
        {
            return Err(EndpointNameError::ForbiddenCharacter { character });
        }
        Ok(Self(text.to_owned()))
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for EndpointName {
    type Error = EndpointNameError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<EndpointName> for String {
    fn from(name: EndpointName) -> Self {
        name.0
    }
}

impl fmt::Display for EndpointName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::EndpointName;
    use crate::error::EndpointNameError;

    #[test]
    fn a_generated_name_is_one_the_parser_accepts() {
        let name = EndpointName::generate().unwrap();

        assert_eq!(EndpointName::parse(name.as_str()).unwrap(), name);
    }

    #[test]
    fn two_generated_names_differ() {
        assert_ne!(
            EndpointName::generate().unwrap(),
            EndpointName::generate().unwrap()
        );
    }

    #[test]
    fn a_name_that_could_reach_another_place_is_refused() {
        for text in [
            "",
            "precision-",
            "other-0123",
            "precision-../escape",
            "precision-a\\b",
            "precision-A1",
            "precision-a b",
            "precision-\u{e9}",
        ] {
            assert!(EndpointName::parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn an_empty_random_part_has_its_own_refusal() {
        assert_eq!(
            EndpointName::parse("precision-"),
            Err(EndpointNameError::EmptyRandomPart)
        );
    }

    #[test]
    fn a_forbidden_random_character_is_named() {
        assert_eq!(
            EndpointName::parse("precision-a/b"),
            Err(EndpointNameError::ForbiddenCharacter { character: '/' })
        );
    }

    #[test]
    fn a_name_that_is_too_long_is_refused() {
        let long = format!("precision-{}", "a".repeat(80));

        assert!(EndpointName::parse(&long).is_err());
    }
}
