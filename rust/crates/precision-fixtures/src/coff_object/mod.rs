//! Original COFF object builder: sections, relocations and primary symbols with their auxiliary records.
//!
//! The builder writes the object layout of the Microsoft PE/COFF specification.
//! It serves the fixtures of the tests that derive extents, flows and declarations from original objects.

mod constants;
mod fixture_relocation;
mod fixture_section;
mod fixture_section_name;
mod fixture_symbol;
mod section_names;
mod symbol_record;
mod writer;

mod short_import;
pub use constants::{DATA_CHARACTERISTICS, DEBUG_CHARACTERISTICS, TEXT_CHARACTERISTICS};
pub use fixture_relocation::FixtureRelocation;
pub use fixture_section::FixtureSection;
pub use fixture_section_name::FixtureSectionName;
pub use fixture_symbol::FixtureSymbol;
pub use short_import::short_import_object;
pub use writer::{object, object_with_addresses, pad_to};
