use std::fs::File;
use std::io::Read;
use std::path::Path;

use precision_resource_bounds::{ResourceBound, ResourceBounds};

use super::error::ReadError;

/// Reads the file at `path`, refusing one larger than the bound on the size of a project file.
///
/// The size is checked before the read and again on what was read, so a file that grows meanwhile is still bounded.
/// A link at `path` itself is not followed.
///
/// # Errors
///
/// [`ReadError::Bound`] for a file that is too large, [`ReadError::Io`] when the file cannot be read.
pub fn read_bounded(path: &Path, bounds: &ResourceBounds) -> Result<Vec<u8>, ReadError> {
    read_opened(&precision_no_follow::open_file(path)?, bounds)
}

/// Reads `file`, which its caller opened and has not read, under the bound on the size of a project file.
pub(super) fn read_opened(file: &File, bounds: &ResourceBounds) -> Result<Vec<u8>, ReadError> {
    bounds.check(ResourceBound::ProjectFileSize, file.metadata()?.len())?;
    read_content(file, bounds)
}

fn read_content(reader: impl Read, bounds: &ResourceBounds) -> Result<Vec<u8>, ReadError> {
    let limit = bounds.limit(ResourceBound::ProjectFileSize);
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    bounds.check(ResourceBound::ProjectFileSize, bytes.len() as u64)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use precision_resource_bounds::{ResourceBoundError, ResourceBounds};

    use super::{ReadError, ResourceBound, read_bounded, read_content};

    #[test]
    fn a_file_at_the_limit_is_admitted_and_one_byte_more_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("physical.jsonl");
        let bounds = ResourceBounds::builder().project_file_size_bytes(3).build();
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(read_bounded(&path, &bounds).unwrap(), b"abc");
        std::fs::write(&path, b"abcd").unwrap();
        assert!(matches!(
            read_bounded(&path, &bounds),
            Err(ReadError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectFileSize,
                limit: 3,
                attempted: 4,
            }))
        ));
    }

    #[test]
    fn content_growth_stops_reading_at_the_first_byte_over_the_limit() {
        let bounds = ResourceBounds::builder().project_file_size_bytes(3).build();
        let mut grown = Cursor::new(b"abcdefgh");
        assert!(matches!(
            read_content(&mut grown, &bounds),
            Err(ReadError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectFileSize,
                limit: 3,
                attempted: 4,
            }))
        ));
        assert_eq!(grown.position(), 4);
        let mut exact = Cursor::new(b"abc");
        assert_eq!(read_content(&mut exact, &bounds).unwrap(), b"abc");
        assert_eq!(exact.position(), 3);
    }
}
