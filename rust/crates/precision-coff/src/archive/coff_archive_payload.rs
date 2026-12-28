use bon::Builder;

use super::{CoffArchiveBacking, CoffArchiveMemberKind};

#[derive(Debug, Builder)]
pub(super) struct CoffArchivePayload<'data> {
    pub kind: CoffArchiveMemberKind,
    pub name: Option<&'data [u8]>,
    pub backing: CoffArchiveBacking<'data>,
    pub physical_size: u64,
}
