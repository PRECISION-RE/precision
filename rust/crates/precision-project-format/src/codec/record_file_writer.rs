use precision_resource_bounds::{ResourceBound, ResourceBounds};
use serde::Serialize;

use super::{RecordFileError, encode_record};
use crate::constants::LINE_FEED;

/// Admits complete canonical lines with their final newline into a single project file.
pub(crate) struct RecordFileWriter<'a> {
    bounds: Option<&'a ResourceBounds>,
    bytes: Vec<u8>,
    lines: usize,
}

impl<'a> RecordFileWriter<'a> {
    pub(crate) fn new(
        bounds: Option<&'a ResourceBounds>,
        minimum: usize,
    ) -> Result<Self, RecordFileError> {
        if let Some(bounds) = bounds {
            bounds.check(
                ResourceBound::ProjectRecordCount,
                u64::try_from(minimum).unwrap_or(u64::MAX),
            )?;
        }
        Ok(Self {
            bounds,
            bytes: Vec::new(),
            lines: 0,
        })
    }

    pub(crate) fn encode<T: Serialize>(&self, record: &T) -> Result<Vec<u8>, RecordFileError> {
        encode_record(record).map_err(|source| RecordFileError::Record {
            line: self.lines + 1,
            source,
        })
    }

    pub(crate) fn push<T: Serialize>(&mut self, record: &T) -> Result<(), RecordFileError> {
        self.push_encoded(&self.encode(record)?)
    }

    pub(crate) fn push_encoded(&mut self, record: &[u8]) -> Result<(), RecordFileError> {
        let next = self.lines + 1;
        if let Some(bounds) = self.bounds {
            bounds.check(
                ResourceBound::ProjectRecordCount,
                u64::try_from(next).unwrap_or(u64::MAX),
            )?;
            bounds.check(
                ResourceBound::ProjectRecordSize,
                u64::try_from(record.len()).unwrap_or(u64::MAX),
            )?;
            let size = self
                .bytes
                .len()
                .saturating_add(record.len())
                .saturating_add(size_of_val(&LINE_FEED));
            bounds.check(
                ResourceBound::ProjectFileSize,
                u64::try_from(size).unwrap_or(u64::MAX),
            )?;
        }
        self.bytes.extend_from_slice(record);
        self.bytes.push(LINE_FEED);
        self.lines = next;
        Ok(())
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        self.bytes
    }
}
