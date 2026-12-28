use super::observations::{observe, resolve_catalog};
use super::{DerivedCatalog, DerivedError, NamespaceState, PendingCause};
use precision_claims::NamespaceId;
use precision_project_format::{EntityFile, ProjectManifest};
use precision_resource_bounds::ResourceBounds;

/// Monotonically excludes invalid complete scopes using each newly revealed arbitration view.
///
/// # Errors
///
/// The refusals of the resolution, of the observations, and of the reads of a current namespace the catalogue
/// left in the store.
#[tracing::instrument(level = "info", skip_all, err)]
pub(crate) fn exclude_changed(
    manifest: &ProjectManifest,
    entities: &[EntityFile],
    catalog: &mut DerivedCatalog,
    bounds: &ResourceBounds,
) -> Result<(), DerivedError> {
    loop {
        let resolution = resolve_catalog(manifest, entities, catalog, bounds)?;
        let mut dirty: Vec<NamespaceId> = Vec::new();
        for identity in catalog.namespaces.keys().copied() {
            if catalog.state(identity) != Some(&NamespaceState::Current) {
                continue;
            }
            let mut changed = manifest
                .selected_analysis()
                .iter()
                .find(|selection| selection.namespace == identity)
                .is_some_and(|selection| {
                    catalog
                        .recipe(identity)
                        .is_some_and(|recipe| recipe.request != selection.request)
                });
            if let Some(reads) = catalog.reads(identity)? {
                for observation in reads.observations() {
                    if observe(observation.selector(), manifest, &resolution, catalog)?.witness()
                        != observation.witness()
                    {
                        changed = true;
                        break;
                    }
                }
            }
            if changed {
                dirty.push(identity);
            }
        }
        if dirty.is_empty() {
            return Ok(());
        }
        for namespace in dirty {
            if let Some(held) = catalog.namespaces.get_mut(&namespace) {
                held.set_state(NamespaceState::Pending {
                    cause: PendingCause::ChangedReads,
                });
            }
        }
    }
}
