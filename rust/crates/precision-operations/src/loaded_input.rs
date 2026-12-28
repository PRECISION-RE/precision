use precision_disassembly::{SectionCode, SectionCodeError};
use precision_loader::{HostedInput, LoadedImage};
use precision_reproducibility::ProviderReproducibility;
use precision_resource_bounds::BoundDeclarations;

mod source;

use source::LoadedInputSource;

/// An image and its backing bytes for input inspection.
#[derive(Debug, Clone)]
pub struct LoadedInput {
    source: LoadedInputSource,
}

impl PartialEq for LoadedInput {
    fn eq(&self, other: &Self) -> bool {
        self.image() == other.image()
            && self.bytes() == other.bytes()
            && self.load_origin() == other.load_origin()
            && self.load_declarations() == other.load_declarations()
    }
}

impl Eq for LoadedInput {}

#[bon::bon]
impl LoadedInput {
    /// Pairs caller-supplied inputs for inspection.
    ///
    /// The native producer requires an accepted loader invocation.
    #[must_use]
    #[builder]
    pub fn new(
        image: LoadedImage,
        bytes: Vec<u8>,
        #[builder(default)] load_origin: ProviderReproducibility,
        #[builder(default)] load_declarations: BoundDeclarations,
    ) -> Self {
        Self {
            source: LoadedInputSource::Supplied {
                image,
                bytes,
                load_origin,
                load_declarations,
            },
        }
    }

    pub(crate) const fn from_hosted(hosted: HostedInput) -> Self {
        Self {
            source: LoadedInputSource::Hosted(hosted),
        }
    }

    pub(crate) const fn hosted(&self) -> Option<&HostedInput> {
        match &self.source {
            LoadedInputSource::Hosted(input) => Some(input),
            LoadedInputSource::Supplied { .. } => None,
        }
    }

    /// Resource roles retained from the actual loading invocation.
    pub const fn load_declarations(&self) -> &BoundDeclarations {
        match &self.source {
            LoadedInputSource::Hosted(input) => input.declarations(),
            LoadedInputSource::Supplied {
                load_declarations, ..
            } => load_declarations,
        }
    }

    /// Actual loader origin retained with the image.
    pub const fn load_origin(&self) -> &ProviderReproducibility {
        match &self.source {
            LoadedInputSource::Hosted(input) => input.origin(),
            LoadedInputSource::Supplied { load_origin, .. } => load_origin,
        }
    }

    /// The image.
    #[must_use]
    pub const fn image(&self) -> &LoadedImage {
        match &self.source {
            LoadedInputSource::Hosted(input) => input.image(),
            LoadedInputSource::Supplied { image, .. } => image,
        }
    }

    /// The bytes of the file.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        match &self.source {
            LoadedInputSource::Hosted(input) => input.bytes(),
            LoadedInputSource::Supplied { bytes, .. } => bytes,
        }
    }

    /// The code of the section called `name`.
    ///
    /// # Errors
    ///
    /// [`SectionCodeError::NoSuchSection`] when the image has no section of that name.
    pub fn section_code(&self, name: &str) -> Result<SectionCode<'_>, SectionCodeError> {
        SectionCode::named(self.image(), self.bytes(), name)
    }
}
