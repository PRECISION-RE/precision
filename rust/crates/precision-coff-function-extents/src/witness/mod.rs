mod coff_extent_witness;
mod coff_object_origin;
mod coff_witness_destination;
mod coff_witness_field;
mod coff_witness_relation;
mod coff_witness_spot;
pub(crate) mod walk_relations;

pub use coff_extent_witness::CoffExtentWitness;
pub use coff_object_origin::CoffObjectOrigin;
pub use coff_witness_destination::CoffWitnessDestination;
pub use coff_witness_field::CoffWitnessField;
pub use coff_witness_relation::CoffWitnessRelation;
pub use coff_witness_spot::CoffWitnessSpot;
