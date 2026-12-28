use super::{RecordFileError, RecordFileWriter};
use crate::constants::LINE_FEED;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use serde::Serialize;

type RecordLineIter<'a> = std::iter::Enumerate<std::slice::Split<'a, u8, fn(&u8) -> bool>>;

/// Canonical JSONL framing and read admission without copying borrowed lines.
#[derive(bon::Builder)]
pub(crate) struct CanonicalLines<'a> {
    lines: RecordLineIter<'a>,
    bounds: &'a ResourceBounds,
}
impl<'a> CanonicalLines<'a> {
    /// Checks the complete file boundary before exposing individual admitted records.
    pub(crate) fn new(
        bytes: &'a [u8],
        bounds: &'a ResourceBounds,
    ) -> Result<Self, RecordFileError> {
        bounds.check(
            ResourceBound::ProjectFileSize,
            u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        )?;
        if bytes.is_empty() {
            return Err(RecordFileError::Empty);
        }
        let body = bytes
            .strip_suffix(&[LINE_FEED])
            .ok_or(RecordFileError::MissingFinalNewline)?;
        Ok(Self::builder()
            .lines(
                body.split((|byte: &u8| *byte == LINE_FEED) as fn(&u8) -> bool)
                    .enumerate(),
            )
            .bounds(bounds)
            .build())
    }
}
impl<'a> Iterator for CanonicalLines<'a> {
    type Item = Result<(usize, &'a [u8]), RecordFileError>;
    fn next(&mut self) -> Option<Self::Item> {
        self.lines.next().map(|(index, line)| {
            let number = index + 1;
            self.bounds.check(
                ResourceBound::ProjectRecordCount,
                u64::try_from(number).unwrap_or(u64::MAX),
            )?;
            if line.is_empty() {
                return Err(RecordFileError::BlankLine { line: number });
            }
            self.bounds.check(
                ResourceBound::ProjectRecordSize,
                u64::try_from(line.len()).unwrap_or(u64::MAX),
            )?;
            Ok((number, line))
        })
    }
}

/// Canonical records with final newlines and optional reader-equivalent write admission.
pub(crate) fn encode_records<T: Serialize>(
    records: &[T],
    bounds: Option<&ResourceBounds>,
) -> Result<Vec<u8>, RecordFileError> {
    let mut writer = RecordFileWriter::new(bounds, records.len())?;
    for record in records {
        writer.push(record)?;
    }
    Ok(writer.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode_record;
    use serde::{Deserialize, Serialize};
    #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct Sample {
        name: String,
    }

    #[test]
    fn generic_records_share_exact_file_line_and_count_admission() {
        let sample = [Sample {
            name: "value".to_owned(),
        }];
        let bytes = encode_records(&sample, None).unwrap();
        let record_size = bytes.len() - std::mem::size_of_val(&LINE_FEED);
        let exact = ResourceBounds::builder()
            .project_file_size_bytes(bytes.len() as u64)
            .project_record_size_bytes(record_size as u64)
            .project_record_count(1)
            .build();
        assert_eq!(encode_records(&sample, Some(&exact)).unwrap(), bytes);
        let (number, line) = CanonicalLines::new(&bytes, &exact)
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(number, 1);
        assert_eq!(decode_record::<Sample>(line).unwrap(), sample[0]);
        for (bound, too_small) in [
            (
                ResourceBound::ProjectFileSize,
                ResourceBounds::builder()
                    .project_file_size_bytes(bytes.len() as u64 - 1)
                    .build(),
            ),
            (
                ResourceBound::ProjectRecordSize,
                ResourceBounds::builder()
                    .project_record_size_bytes(record_size as u64 - 1)
                    .build(),
            ),
            (
                ResourceBound::ProjectRecordCount,
                ResourceBounds::builder().project_record_count(0).build(),
            ),
        ] {
            assert!(matches!(
                encode_records(&sample, Some(&too_small)),
                Err(RecordFileError::Bound(precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: refused, .. })) if refused == bound
            ));
            assert!(
                CanonicalLines::new(&bytes, &too_small)
                    .and_then(|mut lines| lines.next().unwrap())
                    .is_err()
            );
        }
    }

    #[test]
    fn framing_reports_empty_missing_terminator_and_exact_blank_line() {
        let bounds = ResourceBounds::default();
        assert!(matches!(
            CanonicalLines::new(b"", &bounds),
            Err(RecordFileError::Empty)
        ));
        assert!(matches!(
            CanonicalLines::new(b"{}", &bounds),
            Err(RecordFileError::MissingFinalNewline)
        ));
        let mut lines = CanonicalLines::new(b"{}\n\n", &bounds).unwrap();
        assert_eq!(lines.next().unwrap().unwrap(), (1, b"{}".as_slice()));
        assert!(matches!(
            lines.next().unwrap(),
            Err(RecordFileError::BlankLine { line: 2 })
        ));
        assert!(lines.next().is_none());
        assert_eq!(encode_records::<Sample>(&[], Some(&bounds)).unwrap(), b"");
    }
}
