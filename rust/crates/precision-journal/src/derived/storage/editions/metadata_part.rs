/// Physical source of one namespace metadata projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MetadataPart {
    Control,
    Production,
    Attestation,
}
