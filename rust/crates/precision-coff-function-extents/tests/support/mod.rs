//! Helpers shared by the extents tests that qualify a standalone fixture object.

use precision_coff_function_extents::CoffFunctionExtent;

pub(crate) mod pass_context;

mod qualify;

pub(crate) use qualify::qualify;

/// The only extent of a standalone fixture object with one declared root.
pub(crate) fn sole_extent(bytes: &[u8]) -> Result<CoffFunctionExtent, Box<dyn std::error::Error>> {
    let extents = qualify(bytes)?.extents;

    let [extent] = extents.as_slice() else {
        return Err("one declared root".into());
    };

    Ok(extent.clone())
}
