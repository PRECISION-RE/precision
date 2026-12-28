use std::error::Error;

use precision_binary_model::{AddressError, StageMappingError};
use precision_pass_host::PassStop;
use precision_resource_bounds::ResourceBoundError;
use std::collections::TryReserveError;
use thiserror::Error;

use super::image_part::ImagePart;

/// Failure to read an image.
#[derive(Debug, Error)]
pub enum LoadError {
    /// The shared loading context stopped the work.
    #[error("the loading context stopped: {0}")]
    Context(#[from] PassStop),
    /// The allocator refused an admitted capacity request.
    #[error("an admitted image allocation failed: {0}")]
    Allocation(#[from] TryReserveError),
    /// A size or a count read from the input exceeds a resource bound.
    #[error("the input reaches a resource bound")]
    Bound(#[from] ResourceBoundError),
    /// The input is not an image this loader reads.
    #[error("the input is not a portable executable image this loader reads")]
    NotAnImage {
        /// What the library reported.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    /// The image is a portable executable of a kind this loader does not read.
    #[error("the image is a 64-bit portable executable, which this loader does not read")]
    Unsupported64Bit,
    /// A part of the image is malformed.
    #[error("the {part} of the image is malformed")]
    Malformed {
        /// The part that is refused.
        part: ImagePart,
        /// What the library reported.
        #[source]
        source: Box<dyn Error + Send + Sync>,
    },
    /// A part of the image reads beyond the end of the input.
    #[error("the {part} of the image reads {length} bytes at offset {offset:#x}, beyond the input")]
    Truncated {
        /// The part that is cut.
        part: ImagePart,
        /// Offset in the file where the read starts.
        offset: u64,
        /// Bytes the part needs from there.
        length: u64,
    },
    /// An address of the image does not fit the address space.
    #[error("an address of the image does not fit the address space")]
    Address(#[from] AddressError),
    /// The sections of the image overlap, so the file image and the runtime image cannot be mapped.
    #[error("the sections of the image cannot be mapped")]
    Mapping(#[from] StageMappingError),
}

impl From<precision_resource_bounds::ResourceRunError> for LoadError {
    fn from(cause: precision_resource_bounds::ResourceRunError) -> Self {
        match cause {
            precision_resource_bounds::ResourceRunError::Resource(cause) => Self::Bound(cause),
            cause => Self::Context(PassStop::from(cause)),
        }
    }
}
