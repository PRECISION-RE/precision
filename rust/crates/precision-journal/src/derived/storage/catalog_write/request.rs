use precision_claims::NamespaceId;
use precision_resource_bounds::{ResourceAdmission, ResourceBounds, RunAttestation};

use crate::derived::DerivedCatalog;
use crate::derived::storage::WriteIntent;

/// Actual before/proposed catalogues and original publication resources for one transaction.
#[derive(bon::Builder)]
pub(crate) struct CatalogWrite<'catalog, 'resources, A: ResourceAdmission + ?Sized> {
    pub(super) before: &'catalog DerivedCatalog,
    pub(super) after: &'catalog DerivedCatalog,
    pub(super) bounds: &'resources ResourceBounds,
    pub(super) admission: &'resources A,
    pub(super) intent: WriteIntent,
    pub(super) publication: Option<(NamespaceId, &'catalog RunAttestation)>,
    #[builder(default)]
    pub(super) recovered: &'catalog [NamespaceId],
}
