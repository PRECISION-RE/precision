use super::CoffWitnessSpot;

/// Destination that a relocated field names, as the witness lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffWitnessDestination {
    /// A location in an original section.
    Spot(CoffWitnessSpot),
    /// The primary symbol is undefined in this object, so the linker resolves the destination outside it.
    External,
    /// The primary symbol or its field has no section-offset destination.
    Unresolved,
}
