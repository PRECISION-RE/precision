use super::NativeProjectionError;
use crate::ErrorCodes;
use connectrpc::ConnectError;
use precision_contract::precision::analysis::v1 as wire;
use serde::Serialize;
use serde_json::ser::{CompactFormatter, Formatter};
use std::cell::Cell;
use std::io::{self, Write};

/// The only array on the root response is `results`. Its values are objects, so nested
/// arrays in reports and attribution never delimit an item. The generated serializer
/// still chooses every field, omission and escape. Count only bytes accepted by the sink.
pub(super) struct JsonItemChecks<'a> {
    remaining: &'a Cell<usize>,
    limits: &'a [u64],
    objects: usize,
    completed: usize,
    start: usize,
    failure: Option<NativeProjectionError>,
}

struct FixedOutput<'a> {
    remaining: &'a Cell<usize>,
    output: &'a mut [u8],
}

impl Write for FixedOutput<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.output.write(bytes)?;
        self.remaining.set(self.output.len());
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

impl JsonItemChecks<'_> {
    pub(super) const STATE_BYTES: usize = size_of::<Self>()
        + size_of::<Cell<usize>>()
        + size_of::<
            serde_json::Serializer<FixedOutput<'static>, &'static mut JsonItemChecks<'static>>,
        >()
        + size_of::<Result<(), serde_json::Error>>()
        + size_of::<NativeProjectionError>();

    pub(super) fn encode(
        response: &wire::RecomputeSelectedAnalysisResponse,
        limits: &[u64],
        output: &mut [u8],
    ) -> Result<u64, ConnectError> {
        if response.results.len() != limits.len() {
            return Err(ErrorCodes::internal(NativeProjectionError::ItemCount {
                reserved: limits.len(),
                completed: response.results.len(),
            }));
        }
        let capacity = output.len();
        let remaining = Cell::new(capacity);
        let mut checks = JsonItemChecks {
            remaining: &remaining,
            limits,
            objects: 0,
            completed: 0,
            start: 0,
            failure: None,
        };
        let writer = FixedOutput {
            remaining: &remaining,
            output,
        };
        let result = response.serialize(&mut serde_json::Serializer::with_formatter(
            writer,
            &mut checks,
        ));
        if let Some(cause) = checks.failure {
            return Err(ErrorCodes::internal(cause));
        }
        result.map_err(ErrorCodes::internal)?;
        if checks.completed != limits.len() {
            return Err(ErrorCodes::internal(NativeProjectionError::ItemCount {
                reserved: limits.len(),
                completed: checks.completed,
            }));
        }
        Ok((capacity - remaining.get()) as u64)
    }
}

impl Formatter for &mut JsonItemChecks<'_> {
    fn begin_object<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        self.objects += 1;
        CompactFormatter.begin_object(writer)
    }

    fn end_object<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        self.objects -= 1;
        CompactFormatter.end_object(writer)
    }

    fn begin_array_value<W: Write + ?Sized>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        CompactFormatter.begin_array_value(writer, first)?;
        if self.objects == 1 {
            self.start = self.remaining.get();
        }
        Ok(())
    }

    fn end_array_value<W: Write + ?Sized>(&mut self, writer: &mut W) -> io::Result<()> {
        CompactFormatter.end_array_value(writer)?;
        if self.objects == 1 {
            let actual = (self.start - self.remaining.get()) as u64;
            let Some(&reserved) = self.limits.get(self.completed) else {
                self.failure = Some(NativeProjectionError::ItemCount {
                    reserved: self.limits.len(),
                    completed: self.completed + 1,
                });
                return Err(io::ErrorKind::InvalidData.into());
            };
            if actual > reserved {
                self.failure =
                    Some(NativeProjectionError::ResponseExceedsReservation { reserved, actual });
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.completed += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
