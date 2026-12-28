use std::io::{self, Read};
use std::path::Path;

use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::ResourceBound;

use super::InputReadError;
use super::constants::INPUT_READ_BUFFER_BYTES;

pub(super) fn read_stream(
    mut reader: impl Read,
    path: &Path,
    context: &PassContext,
) -> Result<Vec<u8>, PassStop> {
    let mut bytes = Vec::new();
    let mut buffer = [0; INPUT_READ_BUFFER_BYTES];
    let mut budget = PassBudget::new(context);
    loop {
        context.checkpoint()?;
        let length = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(length) => length,
            Err(source) if source.kind() == io::ErrorKind::Interrupted => continue,
            Err(source) => {
                return Err(PassStop::failed(InputReadError::Read {
                    path: path.to_path_buf(),
                    source,
                }));
            }
        };
        let chunk = buffer.get(..length).ok_or_else(|| {
            PassStop::failed(InputReadError::InvalidReadLength {
                returned: length,
                capacity: buffer.len(),
            })
        })?;
        context.resources().checked_total(
            ResourceBound::InputSize,
            u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            u64::try_from(length).unwrap_or(u64::MAX),
        )?;
        budget.charge_payload(length)?;
        bytes
            .try_reserve_exact(length)
            .map_err(|source| PassStop::failed(InputReadError::Allocation(source)))?;
        bytes.extend_from_slice(chunk);
    }
    context.checkpoint()?;
    context.resources().validate_publication()?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{ResourceBoundError, ResourceBounds, ResourceRunError};
    use std::error::Error;
    use std::io::Cursor;

    fn context(bounds: ResourceBounds) -> PassContext {
        precision_fixtures::checked_pass_context(
            &bounds,
            super::super::InputReadPass::declarations(),
        )
    }

    #[test]
    fn actual_stream_length_is_checked_without_trusting_metadata() {
        for (limit, length, accepted) in [
            (0, 0, true),
            (0, 1, false),
            (256, 257, false),
            (257, 257, true),
            (1024, 1024, true),
        ] {
            let context = context(ResourceBounds::builder().input_size_bytes(limit).build());
            let expected = vec![7; length];
            let output = read_stream(Cursor::new(&expected), Path::new("stream"), &context);
            if accepted {
                assert_eq!(output.unwrap(), expected);
            } else {
                assert!(
                    matches!(output, Err(PassStop::Bound(ResourceBoundError::LimitReached {
                    bound: ResourceBound::InputSize, limit: found, attempted,
                })) if found == limit && attempted == length as u64)
                );
                assert!(context.resources().validate_publication().is_err());
            }
        }
    }

    #[test]
    fn input_allocation_has_zero_exact_one_over_and_lifted_memory_admission() {
        for (limit, length, accepted) in [
            (0, 0, true),
            (0, 1, false),
            (256, 257, false),
            (257, 257, true),
            (1024, 1024, true),
        ] {
            let context = context(ResourceBounds::builder().pass_memory_bytes(limit).build());
            let output = read_stream(Cursor::new(vec![7; length]), Path::new("stream"), &context);
            if accepted {
                assert_eq!(output.unwrap().len(), length);
            } else {
                assert!(
                    matches!(output, Err(PassStop::Bound(ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory, limit: found, attempted,
                })) if found == limit && attempted == length as u64)
                );
                assert!(context.resources().validate_publication().is_err());
            }
        }
    }

    #[test]
    fn a_stream_that_grows_beyond_one_chunk_is_refused_at_its_actual_length() {
        let context = context(ResourceBounds::builder().input_size_bytes(65536).build());
        let output = read_stream(Cursor::new(vec![7; 65537]), Path::new("growing"), &context);
        assert!(matches!(
            output,
            Err(PassStop::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::InputSize,
                limit: 65536,
                attempted: 65537,
            }))
        ));
        assert!(context.resources().validate_publication().is_err());
    }

    #[test]
    fn repeated_reads_cannot_reset_memory_or_clear_a_prior_refusal() {
        let context = context(ResourceBounds::builder().pass_memory_bytes(257).build());
        let path = Path::new("stream");
        assert_eq!(
            read_stream(Cursor::new(vec![7; 200]), path, &context)
                .unwrap()
                .len(),
            200
        );
        let refused = ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 257,
            attempted: 300,
        };
        assert!(matches!(
            read_stream(Cursor::new(vec![7; 100]), path, &context),
            Err(PassStop::Bound(found)) if found == refused
        ));
        assert!(read_stream(io::empty(), path, &context).is_err());
        assert_eq!(
            context.resources().validate_publication(),
            Err(ResourceRunError::Resource(refused))
        );
    }

    #[test]
    fn an_expired_read_is_refused_even_for_an_empty_stream() {
        let context = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
        assert!(matches!(
            read_stream(io::empty(), Path::new("expired"), &context),
            Err(PassStop::DeadlineReached)
        ));
        assert_eq!(
            context.resources().validate_publication(),
            Err(ResourceRunError::Stopped {
                bound: ResourceBound::PassTimeBudget
            })
        );
    }

    #[test]
    fn an_undeclared_input_read_fails_closed() {
        let context = precision_fixtures::checked_pass_context(
            &ResourceBounds::default(),
            precision_resource_bounds::BoundDeclarations::default(),
        );
        let output = read_stream(Cursor::new(b"x"), Path::new("undeclared"), &context);
        assert!(matches!(
            output,
            Err(PassStop::ResourceAdmission(ResourceRunError::Undeclared {
                bound: ResourceBound::InputSize
            }))
        ));
        assert_eq!(
            context.resources().validate_publication(),
            Err(ResourceRunError::Undeclared {
                bound: ResourceBound::InputSize
            })
        );
    }

    #[test]
    fn interrupted_reads_resume_without_charging_missing_bytes() {
        struct InterruptedOnce(usize);
        impl Read for InterruptedOnce {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                self.0 += 1;
                match self.0 {
                    1 => Err(io::ErrorKind::Interrupted.into()),
                    2 => {
                        buffer[0] = 7;
                        Ok(1)
                    }
                    _ => Ok(0),
                }
            }
        }
        let context = context(
            ResourceBounds::builder()
                .input_size_bytes(1)
                .pass_memory_bytes(1)
                .build(),
        );
        assert_eq!(
            read_stream(InterruptedOnce(0), Path::new("interrupted"), &context).unwrap(),
            [7]
        );
        assert_eq!(context.resources().validate_publication(), Ok(()));
    }

    #[test]
    fn filesystem_read_failures_keep_the_path_and_immediate_io_cause() {
        struct Refused;
        impl Read for Refused {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::PermissionDenied.into())
            }
        }
        let context = context(ResourceBounds::default());
        let PassStop::Failed(cause) =
            read_stream(Refused, Path::new("denied"), &context).unwrap_err()
        else {
            panic!("expected IO refusal");
        };
        let read = cause.downcast_ref::<InputReadError>().unwrap();
        assert!(matches!(read, InputReadError::Read { path, .. } if path == Path::new("denied")));
        assert_eq!(
            read.source()
                .unwrap()
                .downcast_ref::<io::Error>()
                .unwrap()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn an_invalid_read_length_is_typed_before_any_buffer_copy() {
        struct Invalid;
        impl Read for Invalid {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                Ok(buffer.len() + 1)
            }
        }
        let context = context(ResourceBounds::default());
        let PassStop::Failed(cause) =
            read_stream(Invalid, Path::new("invalid"), &context).unwrap_err()
        else {
            panic!("expected invalid reader");
        };
        assert!(matches!(
            cause.downcast_ref::<InputReadError>(),
            Some(InputReadError::InvalidReadLength {
                returned,
                capacity
            }) if *returned == *capacity + 1
        ));
        assert_eq!(context.resources().validate_publication(), Ok(()));
    }
}
