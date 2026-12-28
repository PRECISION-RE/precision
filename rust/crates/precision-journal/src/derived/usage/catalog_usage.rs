use precision_resource_bounds::{ResourceBound, ResourceBounds};

use super::super::CatalogFigure;

/// The figures of the catalogue at one instant, see the module documentation for each unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct CatalogUsage {
    /// Routed logical namespaces, independent of the number of retained productions.
    pub namespaces: u64,
    /// `N`: every physical production/header occurrence, including retained and invalid material.
    pub physical_headers: u64,
    /// `U`: actual production envelopes, items and owner/element indexes of every family.
    pub namespace_bytes: u64,
    /// `A`: the bytes of the producing attestations.
    pub attestation_bytes: u64,
    /// `R`: logical namespace controls, routes, baseline losses, fences, descriptors, selector and roots.
    pub control_bytes: u64,
    /// Header rows of the sealed families, which stay in the store and count with the headers the count limit judges.
    pub historical_headers: u64,
    /// Header rows of the active families that no route reaches, fenced or malformed, which count likewise.
    pub invalid_headers: u64,
    /// `M`: logical control state slots and variable root revision fields.
    pub lifecycle_bytes: u64,
    /// `E`: the bytes reserved for the state slots and the revision slot to take their largest legal value, a slot
    /// that exceeds its reserve counting for what it holds.
    pub reserved_lifecycle_bytes: u64,
    /// The bytes of the state slots beyond their reserve: protected old usage, already inside `E`.
    pub out_of_envelope_bytes: u64,
}

impl CatalogUsage {
    /// Every header row the store keeps: the routed ones, those of the sealed families, and the unrouted ones. The
    /// count limit is judged against this physical count.
    #[must_use]
    pub const fn header_rows(&self) -> u64 {
        self.physical_headers
    }

    /// `B = U + A + R`, saturating at the largest count.
    #[must_use]
    pub const fn actual_bytes(&self) -> u64 {
        self.namespace_bytes
            .saturating_add(self.attestation_bytes)
            .saturating_add(self.control_bytes)
    }

    /// `O = B - M`: the bytes only an optional publication changes.
    #[must_use]
    pub const fn output_bytes(&self) -> u64 {
        self.actual_bytes().saturating_sub(self.lifecycle_bytes)
    }

    /// The figures that exceed the limits in `bounds`: the namespace count against the count limit and the reserved
    /// bytes against the byte limit. Such a catalogue is kept as it is and declines optional growth.
    #[must_use]
    pub fn exceeded(&self, bounds: &ResourceBounds) -> Vec<CatalogFigure> {
        let mut figures = Vec::new();
        if self.header_rows() > bounds.limit(ResourceBound::DerivedCacheCount) {
            figures.push(CatalogFigure::Namespaces);
        }
        if self.reserved_bytes() > bounds.limit(ResourceBound::DerivedCacheSize) {
            figures.push(CatalogFigure::ReservedBytes);
        }
        figures
    }

    /// `W = O + E`: the bytes the byte limit admits an optional write against, the reserve included.
    #[must_use]
    pub const fn reserved_bytes(&self) -> u64 {
        self.output_bytes()
            .saturating_add(self.reserved_lifecycle_bytes)
    }
}
