use std::io::{self, Read};
use std::path::Path;

use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::ResourceBound;

use super::InputReadError;
use super::announced_size::AnnouncedSize;
use super::constants::{INPUT_BUFFER_GROWTH_FACTOR, INPUT_READ_BUFFER_BYTES};

/// Reads `reader` to its end, under the input and memory bounds of `context`.
///
/// The buffer is reserved once from `size`, and doubles only for what passes the announced length.
/// The announced length is a hint: the bytes read are what counts against the input bound.
/// What is reserved is charged to the memory of the pass.
pub(super) fn read_stream(
    mut reader: impl Read,
    path: &Path,
    size: AnnouncedSize,
    context: &PassContext,
) -> Result<Vec<u8>, PassStop> {
    let mut bytes = Vec::new();
    let mut buffer = [0; INPUT_READ_BUFFER_BYTES];
    let mut budget = PassBudget::new(context);
    let announced = size.length.min(size.limit);
    context.check_bound(ResourceBound::InputSize, announced)?;
    reserve(&mut bytes, announced, path, &mut budget)?;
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
        let total = context.resources().checked_total(
            ResourceBound::InputSize,
            u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            u64::try_from(length).unwrap_or(u64::MAX),
        )?;
        let capacity = u64::try_from(bytes.capacity()).unwrap_or(u64::MAX);
        if total > capacity {
            let doubled = capacity.saturating_mul(INPUT_BUFFER_GROWTH_FACTOR);
            reserve(
                &mut bytes,
                doubled.max(total).min(size.limit),
                path,
                &mut budget,
            )?;
        }
        bytes.extend_from_slice(chunk);
    }
    context.checkpoint()?;
    context.resources().validate_publication()?;
    Ok(bytes)
}

/// Gives `bytes` room for `capacity` bytes, charged to the pass before the allocation.
fn reserve(
    bytes: &mut Vec<u8>,
    capacity: u64,
    path: &Path,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    let held = u64::try_from(bytes.capacity()).unwrap_or(u64::MAX);
    if capacity <= held {
        return Ok(());
    }
    let additional = usize::try_from(capacity - held).unwrap_or(usize::MAX);
    budget.charge_payload(additional)?;
    let capacity = usize::try_from(capacity).unwrap_or(usize::MAX);
    bytes
        .try_reserve_exact(capacity.saturating_sub(bytes.len()))
        .map_err(|source| {
            tracing::debug!(path = %path.display(), capacity, "the input buffer is refused");
            PassStop::failed(InputReadError::Allocation(source))
        })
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

    /// A file that announces `length` bytes under the default input bound.
    fn size(length: usize) -> AnnouncedSize {
        AnnouncedSize {
            length: length as u64,
            limit: ResourceBounds::default().limit(ResourceBound::InputSize),
        }
    }

    #[test]
    fn a_file_that_announces_less_than_it_holds_is_read_whole_without_a_copy_per_chunk() {
        let context = context(ResourceBounds::default());
        let file_bytes = vec![7; INPUT_READ_BUFFER_BYTES * 256];
        let mut read = Vec::new();

        let allocations = allocation_counter::measure(|| {
            read = read_stream(
                Cursor::new(&file_bytes),
                Path::new("grown"),
                size(1),
                &context,
            )
            .unwrap();
        })
        .count_total;

        assert_eq!(read, file_bytes);
        // A doubling from one byte to four megabytes, and no allocation for each of the 256 chunks.
        assert!(allocations <= 24, "{allocations}");
    }

    #[test]
    fn a_file_that_announces_more_than_it_holds_gives_what_it_holds() {
        let context = context(ResourceBounds::default());

        let read = read_stream(
            Cursor::new(b"short"),
            Path::new("shrunk"),
            size(4096),
            &context,
        );

        assert_eq!(read.unwrap(), b"short");
        assert_eq!(context.resources().validate_publication(), Ok(()));
    }

    #[test]
    fn a_buffer_never_passes_the_input_bound_whatever_the_file_announces() {
        const LIMIT: u64 = 100_000;
        for announced in [1, 60_000, u64::MAX] {
            let context = context(ResourceBounds::builder().input_size_bytes(LIMIT).build());
            let size = AnnouncedSize {
                length: announced,
                limit: LIMIT,
            };

            let read = read_stream(
                Cursor::new(vec![7; 70_000]),
                Path::new("bounded"),
                size,
                &context,
            )
            .unwrap();

            assert_eq!(read.len(), 70_000, "{announced}");
            assert!(
                read.capacity() as u64 <= LIMIT,
                "{announced}: {}",
                read.capacity()
            );
        }
    }

    #[test]
    fn the_number_of_allocations_does_not_grow_with_the_size_of_the_input() {
        let context = context(ResourceBounds::default());
        let allocations = |length: usize| {
            let file_bytes = vec![7; length];
            allocation_counter::measure(|| {
                let read = read_stream(
                    Cursor::new(&file_bytes),
                    Path::new("sized"),
                    size(length),
                    &context,
                );
                assert_eq!(read.unwrap().len(), length);
            })
            .count_total
        };

        let few_chunks = allocations(INPUT_READ_BUFFER_BYTES * 4);
        let many_chunks = allocations(INPUT_READ_BUFFER_BYTES * 256);

        assert!(
            many_chunks <= few_chunks + 2,
            "{few_chunks} then {many_chunks}"
        );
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
            let output = read_stream(
                Cursor::new(&expected),
                Path::new("stream"),
                size(length),
                &context,
            );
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
            let output = read_stream(
                Cursor::new(vec![7; length]),
                Path::new("stream"),
                size(length),
                &context,
            );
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
        let output = read_stream(
            Cursor::new(vec![7; 65537]),
            Path::new("growing"),
            size(16),
            &context,
        );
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
            read_stream(Cursor::new(vec![7; 200]), path, size(200), &context)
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
            read_stream(Cursor::new(vec![7; 100]), path, size(100), &context),Err(PassStop::Bound(found)) if found == refused
        ));
        assert!(read_stream(io::empty(), path, size(0), &context).is_err());
        assert_eq!(
            context.resources().validate_publication(),
            Err(ResourceRunError::Resource(refused))
        );
    }

    #[test]
    fn an_expired_read_is_refused_even_for_an_empty_stream() {
        let context = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
        assert!(matches!(
            read_stream(io::empty(), Path::new("expired"), size(0), &context),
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
        let output = read_stream(
            Cursor::new(b"x"),
            Path::new("undeclared"),
            size(1),
            &context,
        );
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
            read_stream(
                InterruptedOnce(0),
                Path::new("interrupted"),
                size(1),
                &context
            )
            .unwrap(),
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
            read_stream(Refused, Path::new("denied"), size(0), &context).unwrap_err()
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
            read_stream(Invalid, Path::new("invalid"), size(0), &context).unwrap_err()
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
