use std::error::Error;

use precision_loader::{ImagePart, LoadError};

/// The conversion of a failure of the library on the headers into the error of an input that is not an image.
pub(super) fn not_an_image(source: impl Error + Send + Sync + 'static) -> LoadError {
    LoadError::NotAnImage {
        source: Box::new(source),
    }
}

/// The conversion of a failure of the library on `part` into the error of a malformed part.
pub(crate) fn malformed<E>(part: ImagePart) -> impl FnOnce(E) -> LoadError
where
    E: Error + Send + Sync + 'static,
{
    move |source| LoadError::Malformed {
        part,
        source: Box::new(source),
    }
}
