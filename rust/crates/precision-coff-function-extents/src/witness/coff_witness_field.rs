use super::{CoffWitnessDestination, CoffWitnessSpot};

/// One relocated field of a walk, with its place, raw relocation type, stored addend and destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoffWitnessField {
    /// Location of the field.
    pub place: CoffWitnessSpot,
    /// Raw relocation type of the field.
    pub relocation_type: object::pe::RelocationType,
    /// Stored addend bits of the field, or `None` when the record writes no encoded field.
    pub stored: Option<u32>,
    /// Destination that the relocation evaluates to.
    pub destination: CoffWitnessDestination,
}
