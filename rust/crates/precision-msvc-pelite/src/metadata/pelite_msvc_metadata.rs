use precision_loader::LoadedImage;
use precision_msvc::{MsvcMetadata, MsvcMetadataRecovery};
use precision_pass_host::{PassBudget, PassStop};

/// PE32 MSVC metadata reader backed by pelite format definitions.
#[derive(Debug, Default, Clone, Copy)]
pub struct PeliteMsvcMetadata;

impl MsvcMetadata for PeliteMsvcMetadata {
    fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(
            precision_resource_bounds::ResourceBound::DeclaredStructureSize,
            precision_resource_bounds::BoundRole::Identity,
        );
        declarations
    }

    fn recover_seh4(
        &self,
        image: &LoadedImage,
        bytes: &[u8],
        request: &precision_msvc::Seh4ScopeRequest<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<precision_msvc::Seh4ScopeTable>, precision_msvc::SehRecoveryError> {
        crate::recover_seh4_scope_table(image, bytes, request, budget).map(Some)
    }

    fn recover_exception(
        &self,
        image: &LoadedImage,
        bytes: &[u8],
        address: precision_binary_model::VirtualAddress,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<precision_cpp::ExceptionFunction>, crate::MsvcRecoveryError> {
        if !crate::exceptions::recognizes(image, bytes, address) {
            return Ok(None);
        }
        crate::recover_exception_function(image, bytes, address, budget).map(Some)
    }

    fn recover(
        &self,
        image: &LoadedImage,
        bytes: &[u8],
        budget: &mut PassBudget<'_>,
    ) -> Result<MsvcMetadataRecovery, PassStop> {
        let mut recovery = crate::rtti::recover_rtti(image, bytes, budget)?;
        let thrown = crate::recover_throw_information(image, bytes, budget)?;
        recovery.throw_infos = thrown.throw_infos;
        recovery.diagnostics.extend(thrown.diagnostics);
        recovery
            .diagnostics
            .sort_by_key(|diagnostic| diagnostic.address);
        Ok(recovery)
    }
}
