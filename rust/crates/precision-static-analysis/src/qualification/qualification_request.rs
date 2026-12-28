use super::NoReturnFunctions;
use precision_binary_model::VirtualAddress;
use precision_decoder::Decoder;
use precision_loader::LoadedImage;

/// Borrowed actual input and providers for rooted instruction qualification.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub struct QualificationRequest<'a> {
    /// Actual retained image.
    pub image: &'a LoadedImage,
    /// Exact original input backing.
    pub bytes: &'a [u8],
    /// Actual selected semantic provider.
    pub decoder: &'a dyn Decoder,
    /// Explicit candidate roots.
    pub additional_entries: &'a [VirtualAddress],
    /// Current mapped effective return declarations.
    #[builder(into)]
    pub no_return_functions: NoReturnFunctions<'a>,
}
