use precision_loader::{HostedInput, LoadedImage};
use precision_reproducibility::ProviderReproducibility;
use precision_resource_bounds::BoundDeclarations;

#[derive(Debug, Clone)]
pub(super) enum LoadedInputSource {
    Hosted(HostedInput),
    Supplied {
        image: LoadedImage,
        bytes: Vec<u8>,
        load_origin: ProviderReproducibility,
        load_declarations: BoundDeclarations,
    },
}
