//! The units of the catalogue's byte and count admission, and the rule that admits optional growth.
//!
//! Every byte count here is a logical encoded size, the key and the value of a row, never the size of the file the
//! engine keeps, its free pages, its compression or the memory of the process. The catalogue keeps these figures:
//!
//! - `N`, every physical production/header occurrence, whatever its role, family or validity;
//! - `U`, actual production envelopes, items and owner/element indexes;
//! - `A`, the bytes of the producing attestations of every family, the sealed ones included;
//! - `R`, logical namespace controls, routes, baseline losses, fences, descriptors, selector and roots;
//! - `B = U + A + R`, the actual catalogue bytes, which the byte limit is measured in;
//! - `M`, the lifecycle bytes: each logical control's state slot and the variable numbers of the root row, the only bytes a
//!   required transition changes;
//! - `O = B - M`, everything else, which only an optional publication changes;
//! - `E`, the reserve: for each header the largest state slot its recipe can legally take, and the widest numbers
//!   of the root row, so a required transition always fits in what was reserved for it.
//!
//! An optional write is admitted when `W = O + E` and `N` do not grow beyond what the limit allows or beyond what the
//! catalogue already held before the write, whichever is larger. A required write is never refused by these figures.

mod catalog_usage;
mod controls;
mod envelope;
mod error;
mod header_lifecycle;
mod measure;
mod measures;
mod physical;

pub use catalog_usage::CatalogUsage;
pub(crate) use controls::{attestation_bytes, layout_bytes};
pub(crate) use envelope::Envelope;
#[cfg(test)]
pub(crate) use envelope::root_variable_bytes;
pub(crate) use measure::measure;
pub(crate) use measures::{Measures, admit_growth, admit_required};
pub(crate) use physical::{Totals, family_row_bytes, physical_measures, recounted_totals};
