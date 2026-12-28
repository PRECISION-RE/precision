use std::io::{self, Write};

use super::error::WireLengthOverflow;

/// Checked serialized byte count without a retained output buffer.
#[derive(Default)]
pub(super) struct CountingWriter {
    bytes: u64,
    #[cfg(test)]
    largest_chunk: usize,
}

impl CountingWriter {
    pub(super) const fn bytes(&self) -> u64 {
        self.bytes
    }
}

impl Write for CountingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        #[cfg(test)]
        {
            self.largest_chunk = self.largest_chunk.max(bytes.len());
        }
        let additional = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.bytes = self.bytes.checked_add(additional).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::FileTooLarge,
                WireLengthOverflow {
                    previous: self.bytes,
                    additional,
                },
            )
        })?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_refuses_without_advancing_the_count_and_keeps_the_cause() {
        let mut writer = CountingWriter {
            bytes: u64::MAX,
            ..Default::default()
        };
        let failure = writer.write(b"x").unwrap_err();
        assert_eq!(writer.bytes(), u64::MAX);
        assert!(failure.get_ref().unwrap().is::<WireLengthOverflow>());
    }

    #[test]
    fn a_large_json_response_is_measured_as_small_writes_without_a_wire_buffer() {
        let text = "x".repeat(1024);
        let entries = vec![text.as_str(); 10000];
        let mut writer = CountingWriter::default();
        serde_json::to_writer(&mut writer, &entries).unwrap();
        assert_eq!(
            writer.bytes(),
            super::super::response_encoding::ResponseEncoding::json_length(&entries).unwrap()
        );
        assert!(writer.bytes() > 10_000_000);
        assert!(writer.largest_chunk <= text.len());
        assert!(std::mem::size_of::<CountingWriter>() < text.len());
    }
}
