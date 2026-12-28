use bon::Builder;
use object::SectionIndex;

use super::CoffSectionBacking;

/// Original section header/name and exact backing, without a function-extent claim.
#[derive(Debug, Clone, Copy, Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffSection<'data> {
    /// Original one-based section index.
    pub index: SectionIndex,
    /// Complete original header, preserving raw flags and name encoding.
    pub header: &'data object::pe::ImageSectionHeader,
    /// Native decoded name bytes, without text conversion.
    pub name: &'data [u8],
    /// Complete original backing status.
    pub backing: CoffSectionBacking<'data>,
}
