use std::fmt;

use serde::{Deserialize, Serialize};

use crate::constants::MAX_ACCOUNT_CHARACTERS;
use crate::error::{AccountIdError, TransportError};
use crate::platform;

/// The operating-system account a process runs as: the security identifier of the user on Windows, the user number
/// on Unix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AccountId(String);

impl AccountId {
    /// The account the current process runs as.
    ///
    /// # Errors
    ///
    /// [`TransportError::AccountRefused`] when the account identifier is refused.
    /// [`TransportError::AccountRead`] when the Windows process token cannot be read.
    pub fn current() -> Result<Self, TransportError> {
        platform::current_account()
    }

    /// The account written as `text`.
    ///
    /// # Errors
    ///
    /// [`AccountIdError`] when `text` is empty, too long, or holds a character no account identifier holds.
    pub fn parse(text: &str) -> Result<Self, AccountIdError> {
        if text.is_empty() {
            return Err(AccountIdError::Empty);
        }
        if text.chars().count() > MAX_ACCOUNT_CHARACTERS {
            return Err(AccountIdError::TooLong {
                limit: MAX_ACCOUNT_CHARACTERS,
            });
        }
        if !text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ':' | '_' | '.'))
        {
            return Err(AccountIdError::ForbiddenCharacter);
        }
        Ok(Self(text.to_owned()))
    }

    /// The account as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for AccountId {
    type Error = AccountIdError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<AccountId> for String {
    fn from(account: AccountId) -> Self {
        account.0
    }
}

impl fmt::Display for AccountId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::AccountId;

    #[test]
    fn the_current_account_is_one_the_parser_accepts() {
        let account = AccountId::current().unwrap();

        assert_eq!(AccountId::parse(account.as_str()).unwrap(), account);
    }

    #[test]
    fn an_account_with_a_character_that_could_inject_a_descriptor_component_is_refused() {
        for text in ["", "S-1-5-21)(A;;GA;;;WD", "S-1-5 21", "uid;1"] {
            assert!(AccountId::parse(text).is_err(), "{text:?}");
        }
    }
}
