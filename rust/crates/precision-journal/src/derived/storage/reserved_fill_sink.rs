use std::io::Write;

use precision_project_format::{EmissionError, EmissionSink};
use precision_store::ReservedFill;

/// Writes the canonical bytes of one emission into the reservation of a store writer.
///
/// An overrun surfaces as a refused write; the reservation then reports the overrun as its fill failure.
pub(crate) struct ReservedFillSink<'fill, 'store> {
    fill: &'fill mut ReservedFill<'store>,
}

impl<'fill, 'store> ReservedFillSink<'fill, 'store> {
    /// Sink over the reservation `fill`.
    pub(crate) fn new(fill: &'fill mut ReservedFill<'store>) -> Self {
        Self { fill }
    }
}

impl EmissionSink for ReservedFillSink<'_, '_> {
    fn accept(&mut self, bytes: &[u8]) -> Result<(), EmissionError> {
        self.fill.write_all(bytes).map_err(|_| EmissionError::Sink)
    }
}
