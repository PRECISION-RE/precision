use crate::{CoffCodeViewRefusal, CoffFunctionExtent, CoffSectionClasses};

/// Every extent of one original object, with the `CodeView` refusals that keep their own outcome.
#[derive(Debug)]
pub struct CoffFunctionExtents {
    /// One extent per distinct declared root, in declaration order.
    pub extents: Vec<CoffFunctionExtent>,
    /// `CodeView` sections and procedure records that could not be admitted.
    pub codeview_refusals: Vec<CoffCodeViewRefusal>,
    /// The class runs of every backed executable section, each section once.
    pub sections: Vec<CoffSectionClasses>,
}

impl CoffFunctionExtents {
    /// Reach declarations of original declarations, flow and per-table MSVC outcomes.
    #[must_use]
    pub fn resource_declarations() -> precision_resource_bounds::BoundDeclarations {
        let mut declarations =
            precision_codeview_coff::CodeViewCoffSection::resource_declarations();
        declarations.extend(&precision_msvc::MsvcMetadata::resource_declarations(
            &precision_msvc_pelite::PeliteMsvcMetadata,
        ));
        declarations
    }
}
