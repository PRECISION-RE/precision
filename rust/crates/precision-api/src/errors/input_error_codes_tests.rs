use std::error::Error;
use std::io;

use connectrpc::ErrorCode;
use precision_operations::{InputReadError, OperationError};
use precision_pass_host::{
    MemoryInFlightRecord, Pass, PassContext, PassHost, PassIdentity, PassSelection, PassStop,
    PassTrigger,
};
use precision_resource_bounds::{ResourceBound, ResourceRunError};

use super::ErrorCodes;

struct ReadRefusal(PassIdentity);

impl Pass for ReadRefusal {
    type Output = ();

    fn identity(&self) -> &PassIdentity {
        &self.0
    }

    fn run(&self, _: &PassContext) -> Result<std::ops::ControlFlow<()>, PassStop> {
        Err(PassStop::failed(InputReadError::Read {
            path: "denied".into(),
            source: io::ErrorKind::PermissionDenied.into(),
        }))
    }
}

#[test]
fn input_read_sources_keep_their_codes_and_internal_causes_stay_private() {
    let pass = ReadRefusal(
        PassIdentity::built_in(precision_operations::constants::READ_INPUT_PASS_NAME).unwrap(),
    );
    let host = PassHost::builder()
        .bounds(precision_resource_bounds::ResourceBounds::default())
        .selection(PassSelection::normal())
        .record(std::sync::Arc::new(MemoryInFlightRecord::new()))
        .build();
    let allocation = Vec::<u8>::new().try_reserve_exact(usize::MAX).unwrap_err();
    for (cause, expected) in [
        (
            InputReadError::Read {
                path: "missing".into(),
                source: io::ErrorKind::NotFound.into(),
            },
            ErrorCode::NotFound,
        ),
        (
            InputReadError::Read {
                path: "denied".into(),
                source: io::ErrorKind::PermissionDenied.into(),
            },
            ErrorCode::PermissionDenied,
        ),
        (
            InputReadError::Read {
                path: "broken".into(),
                source: io::ErrorKind::BrokenPipe.into(),
            },
            ErrorCode::FailedPrecondition,
        ),
        (
            InputReadError::Allocation(allocation),
            ErrorCode::ResourceExhausted,
        ),
        (
            InputReadError::InvalidReadLength {
                returned: 2,
                capacity: 1,
            },
            ErrorCode::Internal,
        ),
    ] {
        let failure = host
            .run_with(&pass, PassTrigger::Requested, |_| {
                Err::<std::ops::ControlFlow<()>, _>(PassStop::failed(cause))
            })
            .unwrap_err();
        let response = ErrorCodes::of(OperationError::from(failure));
        assert_eq!(response.code, expected);
        if expected == ErrorCode::Internal {
            assert_eq!(
                response.message.as_deref(),
                Some(super::constants::INTERNAL_ERROR_MESSAGE)
            );
        }
        let mut source = response.source();
        let mut found = false;
        while let Some(cause) = source {
            found |= cause.downcast_ref::<InputReadError>().is_some();
            source = cause.source();
        }
        assert!(found);
    }
}

#[test]
fn direct_checked_admission_distinguishes_deadline_from_declaration_failure() {
    assert_eq!(
        ErrorCodes::code(&OperationError::from(ResourceRunError::Stopped {
            bound: ResourceBound::PassTimeBudget
        })),
        ErrorCode::DeadlineExceeded
    );
    let response = ErrorCodes::of(OperationError::from(ResourceRunError::Undeclared {
        bound: ResourceBound::InputSize,
    }));
    assert_eq!(response.code, ErrorCode::Internal);
    assert_eq!(
        response.message.as_deref(),
        Some(super::constants::INTERNAL_ERROR_MESSAGE)
    );
}
