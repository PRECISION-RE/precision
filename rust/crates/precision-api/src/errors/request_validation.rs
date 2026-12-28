use connectrpc::{ConnectError, ErrorCode};
use protovalidate_buffa::{Validate, ValidationError};

use super::constants::INVALID_REQUEST_REMEDY;
use super::error_codes::ErrorCodes;
use super::refusal_detail::with_remedy;

/// The validation of a request at the entry of a handler, before any domain value is built.
#[derive(Debug, Clone, Copy)]
pub struct RequestValidation;

impl RequestValidation {
    /// Runs the validation rules the contract declares on `request`.
    ///
    /// # Errors
    ///
    /// An `invalid_argument` response names each field that breaks a rule.
    /// A rule that cannot run yields a generic `internal` response and a full server diagnostic.
    pub fn check<M: Validate>(request: &M) -> Result<(), ConnectError> {
        request.validate().map_err(Self::refusal)
    }

    fn refusal(error: ValidationError) -> ConnectError {
        if error.compile_error.is_some() || error.runtime_error.is_some() {
            return ErrorCodes::internal(error);
        }
        let violations: Vec<String> = error
            .violations
            .iter()
            .map(|violation| {
                let field: Vec<String> = violation
                    .field
                    .elements
                    .iter()
                    .filter_map(|element| element.field_name.as_ref().map(ToString::to_string))
                    .collect();
                format!("{}: {}", field.join("."), violation.message)
            })
            .collect();
        // A violation can quote the request. Only the fixed advice belongs outside the mark.
        with_remedy(
            ConnectError::new(ErrorCode::InvalidArgument, violations.join("; ")),
            INVALID_REQUEST_REMEDY,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use connectrpc::ErrorCode;
    use precision_contract::precision::operation::v1::GetTaskRequest;
    use protovalidate_buffa::ValidationError;

    use super::RequestValidation;
    use crate::errors::test_error_log::TestErrorLog;

    #[test]
    fn rule_defects_are_logged_and_retained_with_a_generic_response() {
        for error in [
            ValidationError {
                compile_error: Some("private compiler failure".into()),
                ..ValidationError::default()
            },
            ValidationError {
                runtime_error: Some("private runtime failure".into()),
                ..ValidationError::default()
            },
        ] {
            let log = TestErrorLog::default();
            let original = error.clone();

            let connect = log.capture(|| RequestValidation::refusal(error));

            assert_eq!(connect.code, ErrorCode::Internal);
            assert_eq!(connect.message.as_deref(), Some("internal server error"));
            let source = connect
                .source()
                .unwrap()
                .downcast_ref::<ValidationError>()
                .unwrap();
            assert_eq!(source.compile_error, original.compile_error);
            assert_eq!(source.runtime_error, original.runtime_error);
            assert!(log.text().contains(&original.to_string()));
            assert!(log.text().contains("ValidationError"));
        }
    }

    #[test]
    fn an_invalid_request_keeps_its_field_refusal_detail() {
        let request = GetTaskRequest::default();

        let error = RequestValidation::check(&request).unwrap_err();

        assert_eq!(error.code, ErrorCode::InvalidArgument);
        assert!(error.message.as_deref().unwrap().contains("task_id"));
    }
}
