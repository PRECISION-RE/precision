use precision_contract::precision::analysis::v1::DisassembleLinearResponse;
use precision_contract::precision::query::v1::CodeResponse;
use serde::de::DeserializeOwned;

use super::ListedPage;
use super::code_listing::code_listing;
use super::constants::{FUNCTION_COMMAND, LINEAR_COMMAND, RANGE_COMMAND};
use super::linear_listing::linear_listing;
use crate::error::CommandLineError;

/// The listing view of the answers that show code.
#[derive(Debug, Clone, Copy)]
pub struct Listing;

impl Listing {
    /// The listing of the `ProtoJSON` `answer` of `command`, `None` for a command that has no listing.
    ///
    /// The listing ends without a line break; a page with nothing to show is empty.
    ///
    /// # Errors
    ///
    /// [`CommandLineError::MalformedAnswer`] when `answer` is not the answer of the command.
    pub fn of(
        command: &str,
        answer: &str,
        page: ListedPage,
    ) -> Result<Option<String>, CommandLineError> {
        let lines = match command {
            FUNCTION_COMMAND | RANGE_COMMAND => {
                code_listing(&Self::read::<CodeResponse>(answer)?, page)
            }
            LINEAR_COMMAND => {
                linear_listing(&Self::read::<DisassembleLinearResponse>(answer)?, page)
            }
            _ => return Ok(None),
        };
        Ok(Some(lines.join("\n")))
    }

    fn read<T: DeserializeOwned>(answer: &str) -> Result<T, CommandLineError> {
        serde_json::from_str(answer).map_err(CommandLineError::MalformedAnswer)
    }
}
