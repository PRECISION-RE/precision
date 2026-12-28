//! Fixed role-aware namespace census before actual metadata or payload consumption.

mod assessment;
pub(super) mod request;
mod rows;

pub(in crate::derived::storage) use assessment::{
    CompactScopedOutcome, INLINE_OUTCOMES, NamespaceAssessment, ScopedOutcome,
};
pub(in crate::derived::storage) use request::NamespaceRead;
