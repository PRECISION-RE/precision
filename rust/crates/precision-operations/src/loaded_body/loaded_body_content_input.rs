use precision_binary_model::{BitCount, StageAddress};
use precision_claims::FunctionBody;

use crate::LoadedInput;

/// Actual retained loaded input and borrowed geometry for complete content admission.
#[derive(Debug, bon::Builder)]
pub struct LoadedBodyContentInput<'loaded, 'body> {
    /// Immutable bytes, image mapping and actual captured loader origin.
    pub loaded: &'loaded LoadedInput,
    /// Canonical requested coverage in its original image stage.
    pub body: &'body FunctionBody,
    /// Distinguished entry in the requested body stage.
    pub entry: StageAddress,
    /// Declared execution-mode width, without instruction qualification.
    pub mode: BitCount,
}
