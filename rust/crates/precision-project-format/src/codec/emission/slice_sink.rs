use super::EmissionSink;
use crate::EmissionError;

/// Canonical emission into an already owned exact output slice.
#[derive(Debug)]
pub struct SliceSink<'bytes> {
    bytes: &'bytes mut [u8],
    written: usize,
    failure: Option<SliceSinkError>,
}

impl<'bytes> SliceSink<'bytes> {
    /// Borrows the complete destination without allocating storage.
    pub fn new(bytes: &'bytes mut [u8]) -> Self {
        Self {
            bytes,
            written: 0,
            failure: None,
        }
    }

    /// Confirms exact completion, preserving the first rejected write.
    ///
    /// # Errors
    /// An overflowing write or an incompletely filled destination.
    pub fn finish(self) -> Result<(), SliceSinkError> {
        if let Some(failure) = self.failure {
            return Err(failure);
        }
        if self.written != self.bytes.len() {
            return Err(SliceSinkError::Underfilled {
                capacity: self.bytes.len(),
                written: self.written,
            });
        }
        Ok(())
    }
}

impl EmissionSink for SliceSink<'_> {
    fn accept(&mut self, bytes: &[u8]) -> Result<(), EmissionError> {
        if self.failure.is_some() {
            return Err(EmissionError::Sink);
        }
        let capacity = self.bytes.len();
        let Some(destination) = self
            .bytes
            .get_mut(self.written..)
            .and_then(|remaining| remaining.get_mut(..bytes.len()))
        else {
            self.failure = Some(SliceSinkError::Overflow {
                capacity,
                written: self.written,
                additional: bytes.len(),
            });
            return Err(EmissionError::Sink);
        };
        destination.copy_from_slice(bytes);
        self.written += bytes.len();
        Ok(())
    }
}

/// Exact output storage cannot contain the emitted byte sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SliceSinkError {
    /// The next whole write exceeds the remaining storage.
    #[error("emission slice capacity {capacity} cannot hold {additional} bytes after {written}")]
    Overflow {
        /// Complete destination size.
        capacity: usize,
        /// Previously accepted bytes.
        written: usize,
        /// Rejected whole write size.
        additional: usize,
    },
    /// Emission ended before filling the complete destination.
    #[error("emission slice holds {written} bytes; expected {capacity}")]
    Underfilled {
        /// Complete destination size.
        capacity: usize,
        /// Bytes accepted before completion.
        written: usize,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_empty_and_partitioned_writes_allocate_nothing() {
        let mut empty = [];
        let mut bytes = [0; 4];
        let allocations = allocation_counter::measure(|| {
            let mut sink = SliceSink::new(&mut empty);
            sink.accept(b"").unwrap();
            sink.finish().unwrap();
            let mut sink = SliceSink::new(&mut bytes);
            sink.accept(b"a").unwrap();
            sink.accept(b"").unwrap();
            sink.accept(b"bcd").unwrap();
            sink.finish().unwrap();
        });
        assert_eq!(allocations.count_total, 0, "{allocations:?}");
        assert_eq!(&bytes, b"abcd");
    }

    #[test]
    fn overflowing_writes_are_atomic_and_preserve_the_first_cause() {
        let mut bytes = [0xaa; 4];
        let mut sink = SliceSink::new(&mut bytes);
        sink.accept(b"ab").unwrap();
        assert!(matches!(sink.accept(b"cde"), Err(EmissionError::Sink)));
        assert!(matches!(sink.accept(b"c"), Err(EmissionError::Sink)));
        assert_eq!(
            sink.finish(),
            Err(SliceSinkError::Overflow {
                capacity: 4,
                written: 2,
                additional: 3
            })
        );
        assert_eq!(bytes, [b'a', b'b', 0xaa, 0xaa]);
        let mut empty = [];
        let mut sink = SliceSink::new(&mut empty);
        assert!(matches!(sink.accept(b"x"), Err(EmissionError::Sink)));
        assert_eq!(
            sink.finish(),
            Err(SliceSinkError::Overflow {
                capacity: 0,
                written: 0,
                additional: 1
            })
        );
    }

    #[test]
    fn short_emission_retains_exact_completion_figures() {
        let mut bytes = [0; 4];
        let mut sink = SliceSink::new(&mut bytes);
        sink.accept(b"ab").unwrap();
        assert_eq!(
            sink.finish(),
            Err(SliceSinkError::Underfilled {
                capacity: 4,
                written: 2
            })
        );
    }

    #[test]
    fn actual_element_identity_and_record_bytes_fill_exact_slices_without_allocating() {
        use crate::{EmissionMode, emit_scoped, encode_identity, encode_record};
        use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
        use precision_claims::Element;

        let element = Element::new(
            InputIdentity::of_content(b"element input"),
            StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)),
        );
        for (mode, expected) in [
            (EmissionMode::Identity, encode_identity(&element).unwrap()),
            (EmissionMode::Record, encode_record(&element).unwrap()),
        ] {
            let mut bytes = vec![0; expected.len()];
            let allocations = allocation_counter::measure(|| {
                let mut sink = SliceSink::new(&mut bytes);
                emit_scoped(&element, mode, &mut sink).unwrap();
                sink.finish().unwrap();
            });
            assert_eq!(allocations.count_total, 0, "{allocations:?}");
            assert_eq!(bytes, expected);
        }
    }
}
