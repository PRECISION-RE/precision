use object::LittleEndian as LE;
use object::pe::IMAGE_FILE_MACHINE_I386;
use precision_binary_model::{InputIdentity, RelativeVirtualAddress, VirtualAddress};
use precision_loader::{LoadError, LoadedImage, Loader, LoaderBudget, Machine};
use precision_pass_host::PassContext;
use precision_resource_bounds::{BoundDeclarations, BoundRole, ResourceBound};

use crate::directories::{
    read_exports, read_imports, read_load_configuration, read_relocations, read_tls,
};
use crate::image::read_sections;
use crate::reader::ImageReader;

/// The loader of PE32 images over the `object` crate.
#[derive(Debug, Default, Clone, Copy)]
pub struct ObjectLoader;

impl Loader for ObjectLoader {
    fn resource_declarations(&self) -> BoundDeclarations {
        let mut declarations = LoaderBudget::resource_declarations();
        for bound in [
            ResourceBound::InputSize,
            ResourceBound::DeclaredStructureSize,
        ] {
            declarations.declare(bound, BoundRole::Attestation);
        }
        declarations
    }

    fn load_in_context(
        &self,
        input: &[u8],
        context: &PassContext,
    ) -> Result<LoadedImage, LoadError> {
        let mut section_headers = Vec::new();
        let reader = ImageReader::open(input, context, &mut section_headers)?;
        reader.charge_payload(size_of::<LoadedImage>())?;
        let layout = read_sections(&reader)?;
        let headers = reader.file().nt_headers();
        let machine = match headers.file_header.machine.get(LE) {
            IMAGE_FILE_MACHINE_I386 => Machine::I386,
            other => Machine::Other(other.0),
        };
        let entry_point = match headers.optional_header.address_of_entry_point.get(LE) {
            0 => None,
            relative => Some(RelativeVirtualAddress::new(relative)),
        };
        Ok(LoadedImage::builder()
            .identity(InputIdentity::of_content(input))
            .machine(machine)
            .image_base(VirtualAddress::new(u64::from(reader.image_base())))
            .maybe_entry_point(entry_point)
            .sections(layout.sections)
            .mapping(layout.mapping)
            .imports(read_imports(&reader)?)
            .maybe_exports(read_exports(&reader)?)
            .relocations(read_relocations(&reader)?)
            .maybe_tls(read_tls(&reader)?)
            .maybe_load_configuration(read_load_configuration(&reader)?)
            .build())
    }
}
