use serde::Serialize;
use serde::de::DeserializeOwned;

use super::canonical_write::{Verification, write_canonical};
use super::error::RecordError;

/// Writes `record` in the canonical form of RFC 8785: no whitespace, members sorted, numbers and strings normalised.
///
/// The record is written as it is visited, without a tree of its values.
/// An object can be serialized more than once, so `record` must serialize the same way every time.
///
/// # Errors
///
/// [`RecordError::Capture`] when the record or one of its map keys refuses to serialize.
/// [`RecordError::MemberNameDecode`] when the canonical name of a map key cannot be read back.
/// [`RecordError::MemberNameMissing`] when the canonical name probe of a map key contains no name.
/// [`RecordError::Encode`] when the record cannot be written as canonical JSON.
/// [`RecordError::UnsafeInteger`] when an integer lies outside the safe JSON number range.
/// [`RecordError::ChangedWhileWritten`] when the member names, count or shape of an object change between visits.
pub fn encode_record<T: Serialize>(record: &T) -> Result<Vec<u8>, RecordError> {
    let mut bytes = Vec::new();
    write_canonical(record, &mut bytes)?;
    Ok(bytes)
}

/// Reads a record, refusing bytes that are not exactly its canonical form.
///
/// Reading and writing again gives the same bytes, so a file the codec accepted is a file the codec would write.
/// The canonical form is compared with `bytes` as it is written, without building a second copy of the whole record.
///
/// # Errors
///
/// [`RecordError::Malformed`] when the bytes are not a record of the expected shape, and
/// [`RecordError::NotCanonical`] when they are one in another spelling.
/// The errors of [`encode_record`] when the record read has no canonical form.
pub fn decode_record<T: Serialize + DeserializeOwned>(bytes: &[u8]) -> Result<T, RecordError> {
    let record: T = serde_json::from_slice(bytes).map_err(RecordError::Malformed)?;
    let mut verification = Verification::new(bytes);
    write_canonical(&record, &mut verification)?;
    if verification.matches() {
        Ok(record)
    } else {
        Err(RecordError::NotCanonical)
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::{RecordError, decode_record, encode_record};

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Sample {
        zebra: String,
        apple: u32,
    }

    fn sample() -> Sample {
        Sample {
            zebra: "z".to_owned(),
            apple: 1,
        }
    }

    #[test]
    fn members_are_sorted_and_no_whitespace_is_written() {
        assert_eq!(
            encode_record(&sample()).unwrap(),
            br#"{"apple":1,"zebra":"z"}"#
        );
    }

    #[test]
    fn a_canonical_record_is_read_back_and_written_identically() {
        let bytes = encode_record(&sample()).unwrap();
        let record: Sample = decode_record(&bytes).unwrap();
        assert_eq!(record, sample());
        assert_eq!(encode_record(&record).unwrap(), bytes);
    }

    #[test]
    fn a_valid_record_in_another_spelling_is_refused_as_not_canonical() {
        let spaced = br#"{"apple": 1, "zebra": "z"}"#;
        assert!(matches!(
            decode_record::<Sample>(spaced),
            Err(RecordError::NotCanonical)
        ));
        let reordered = br#"{"zebra":"z","apple":1}"#;
        assert!(matches!(
            decode_record::<Sample>(reordered),
            Err(RecordError::NotCanonical)
        ));
    }

    #[test]
    fn bytes_that_are_not_a_record_are_refused_as_malformed() {
        assert!(matches!(
            decode_record::<Sample>(b"{"),
            Err(RecordError::Malformed(_))
        ));
        assert!(matches!(
            decode_record::<Sample>(br#"{"apple":"one","zebra":"z"}"#),
            Err(RecordError::Malformed(_))
        ));
    }
}
