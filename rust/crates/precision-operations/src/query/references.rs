use precision_binary_model::VirtualAddress;

use super::{AddressPlacement, InstructionStanding, ReferenceRow};

/// One page of the rows of a reference query and where the queried address stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct References {
    /// Runtime form of the queried address, absent for a file offset the image maps nowhere.
    pub address: Option<VirtualAddress>,
    /// Where the queried address stands.
    pub placement: AddressPlacement,
    /// Whether an instruction starts at a queried source; absent for a queried destination.
    pub source_standing: Option<InstructionStanding>,
    /// Rows ordered by source and then destination.
    pub rows: Vec<ReferenceRow>,
}
