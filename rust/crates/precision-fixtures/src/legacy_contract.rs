//! Frozen contract types and generated services for incompatible-peer tests.

mod descriptor;
mod wire;

pub use wire::precision;

/// Original descriptor set used by the frozen generated services.
#[must_use]
pub const fn descriptor_bytes() -> &'static [u8] {
    descriptor::DESCRIPTOR_BYTES
}
