//! The qualification of a standalone fixture object, read as the whole output.

use precision_coff::CoffMaterial;
use precision_coff_function_extents::{
    CoffFunctionExtents, CoffObjectOrigin, qualify_function_extents,
};
use precision_decoder_iced_x86::IcedDecoder;
use precision_pass_host::PassBudget;

use super::pass_context::context;

/// The whole qualification of a standalone fixture object: its extents and its refusals.
pub(crate) fn qualify(bytes: &[u8]) -> Result<CoffFunctionExtents, Box<dyn std::error::Error>> {
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(bytes, &mut budget)?;
    Ok(qualify_function_extents(
        &material,
        &IcedDecoder,
        &CoffObjectOrigin::Standalone,
        &mut budget,
    )?)
}
