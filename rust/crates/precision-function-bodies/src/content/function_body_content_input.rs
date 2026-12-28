use bon::Builder;
use precision_binary_model::{BitCount, Machine, StageAddress};
use precision_claims::FunctionBody;

use crate::FunctionBodyBacking;

/// Borrowed geometry, entry, architecture and original backing for content admission.
#[derive(Debug, Builder)]
pub struct FunctionBodyContentInput<'body, 'pieces, 'data> {
    /// Existing canonical function-body geometry.
    pub body: &'body FunctionBody,
    /// Distinguished entry in the body's actual image stage.
    pub entry: StageAddress,
    /// Declared processor family, independent of byte equality.
    pub machine: Machine,
    /// Declared execution-mode width.
    pub mode: BitCount,
    /// Original backing pieces, including consistent overlapping or adjacent fragments.
    pub backing: &'pieces [FunctionBodyBacking<'data>],
}
