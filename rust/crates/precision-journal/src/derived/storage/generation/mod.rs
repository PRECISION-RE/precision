//! The generation owner: which family generations exist, which one the selector names, and where each namespace is
//! routed. Readers and writers of the derived rows resolve every table through this owner.

mod active_families;
mod advance;
pub(super) mod baseline_losses;
mod families;
mod faults;
mod fences;
mod isolation_cause;
mod isolation_report;
mod scoped_family_directory;
mod scoped_fences;
pub use self::isolation_cause::IsolationCause;
pub use self::isolation_report::{FamilyIsolation, IsolationReport};
mod namespace_faults;
mod routed_headers;
mod routes;
mod selector;

pub(crate) use self::active_families::ActiveFamilies;
pub use self::advance::GenerationAdvance;
pub(crate) use self::advance::{advance_generation, isolate_generations};
pub use self::baseline_losses::DiscardedBaselines;
pub(crate) use self::baseline_losses::{
    baseline_is_lost, baseline_loss_bytes, baseline_loss_bytes_until, record_baseline_loss,
    record_discarded_baselines, remove_baseline_loss,
};
pub(crate) use self::families::FamilyDirectory;
pub(crate) use self::faults::scan_family_faults;
pub use self::faults::{FamilyFault, FamilyFaultSite};
pub(crate) use self::fences::{
    FenceRecord, Fences, RowRoute, element_namespace, is_fenced, owner_namespace, write_fence,
};
pub use self::namespace_faults::NamespaceFencing;
pub(crate) use self::namespace_faults::scan_namespace_faults;
#[cfg(test)]
pub(crate) use self::routed_headers::ROUTE_CURSOR_BYTES;
pub(crate) use self::routed_headers::visit_routed_namespaces_until;
pub(in crate::derived::storage) use self::routes::visit_routes_after;
pub(crate) use self::routes::{
    create_route, namespace_generation, remove_route, require_routed_to, review_routes,
    route_bytes_of, tables_of,
};
pub(crate) use self::scoped_family_directory::ScopedFamilyDirectory;
pub(crate) use self::scoped_fences::ScopedFences;
pub(crate) use self::selector::{selected_generation, selected_tables};
