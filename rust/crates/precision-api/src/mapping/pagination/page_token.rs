//! The opaque page token of a listing: its binding and the last considered item.

use connectrpc::{ConnectError, ErrorCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Cursor of a listing: the binding the listing was issued under and the identity of its last item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PageToken<B, A = String> {
    /// Binding the listing was read under; a page under another binding is refused as stale.
    pub(crate) binding: B,
    /// Identity of the last item of the previous page; the next page starts strictly after it.
    pub(crate) after: A,
}

impl<B: DeserializeOwned> PageToken<B> {
    /// The cursor of `text`, `None` for the first page, which carries an empty token.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::InvalidArgument`] when `text` is not a token this server issued.
    pub(crate) fn read(text: &str) -> Result<Option<Self>, ConnectError> {
        if text.is_empty() {
            return Ok(None);
        }
        let invalid =
            || ConnectError::new(ErrorCode::InvalidArgument, "the page token is not valid");
        let bytes = base16ct::mixed::decode_vec(text).map_err(|_| invalid())?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| invalid())
    }
}

impl<B: Serialize, A: Serialize> PageToken<B, A> {
    /// The token that resumes this cursor.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::Internal`] when the cursor cannot be encoded.
    #[cfg(test)]
    pub(crate) fn issue(&self) -> Result<String, ConnectError> {
        serde_json::to_vec(self)
            .map(|bytes| base16ct::lower::encode_string(&bytes))
            .map_err(|error| {
                ConnectError::new(ErrorCode::Internal, "the page token cannot be written")
                    .with_source(error)
            })
    }

    /// Cursor serialization admitted before either byte or hexadecimal buffer allocation.
    pub(crate) fn issue_with_budget(
        &self,
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<String, ConnectError> {
        let length = crate::mapping::response::ResponseEncoding::json_length(self)?;
        budget
            .charge_storage::<u8>(usize::try_from(length).unwrap_or(usize::MAX))
            .map_err(super::page_admission::resource_failure)?;
        let bytes = serde_json::to_vec(self).map_err(|source| {
            ConnectError::internal("the page token cannot be written").with_source(source)
        })?;
        budget
            .charge_storage::<String>(base16ct::encoded_len(&bytes))
            .map_err(super::page_admission::resource_failure)?;
        Ok(base16ct::lower::encode_string(&bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::PageToken;

    #[test]
    fn issued_bytes_stay_lowercase_and_both_hex_cases_decode() {
        let cursor = PageToken {
            binding: (),
            after: "é\"\\".to_owned(),
        };
        let issued = cursor.issue().unwrap();
        let expected =
            base16ct::lower::encode_string(r#"{"binding":null,"after":"é\"\\"}"#.as_bytes());
        assert_eq!(issued, expected);
        assert_eq!(
            PageToken::<()>::read(&issued).unwrap(),
            Some(cursor.clone())
        );
        assert_eq!(
            PageToken::<()>::read(&issued.to_uppercase()).unwrap(),
            Some(cursor)
        );
    }

    #[test]
    fn malformed_hex_and_non_json_bytes_are_refused() {
        for token in ["a", "gg", "ff", "7b"] {
            assert!(PageToken::<()>::read(token).is_err());
        }
        assert_eq!(PageToken::<()>::read("").unwrap(), None);
    }
}
