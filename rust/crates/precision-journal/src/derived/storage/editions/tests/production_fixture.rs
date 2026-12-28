use precision_binary_model::InputIdentity;

use super::super::production::NamespaceProduction;

/// Complete structural envelope source with the requested frozen-input cardinality.
pub(in crate::derived::storage::editions) fn production(
    frozen_inputs: usize,
) -> NamespaceProduction {
    let header = crate::derived::tests::support::stored_header_with_frozen_inputs(frozen_inputs);
    NamespaceProduction {
        namespace: header.recipe.namespace().unwrap(),
        recipe: header.recipe,
        read_revision: header.read_revision,
        mapping: header.mapping,
        evidence: header.evidence,
        bytes: header.bytes,
        memory: header.memory,
        counts: header.counts,
        content_digest: header.content_digest,
        producing_attestation: Some(InputIdentity::of_content(b"producing capacities")),
    }
}

pub(in crate::derived::storage) fn write_large_pending_source(
    writer: &mut impl precision_store::StoreWriter,
    tables: &crate::derived::FamilyTables,
    discriminator: u64,
) -> (precision_claims::NamespaceId, u64) {
    use super::super::control::NamespaceControl;
    use super::super::location::EditionLocation;
    use precision_project_format::encode_record;
    use precision_resource_bounds::ResourceBounds;
    use precision_resource_bounds::ScopedMemory;

    let mut production = production(1000);
    production.recipe.qualification = InputIdentity::of_content(&discriminator.to_le_bytes());
    production.namespace = production.recipe.namespace().unwrap();
    let attestation = b"{}";
    production.producing_attestation = Some(InputIdentity::of_content(attestation));
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let location = EditionLocation {
        namespace: production.namespace,
        edition: production.identity_in(&memory).unwrap(),
    };
    let control = NamespaceControl {
        observed: location.edition,
        confirmed: Some(location.edition),
        state: crate::NamespaceState::Pending {
            cause: crate::PendingCause::Cycle {
                namespaces: (0_u64..64)
                    .map(|index| {
                        precision_claims::NamespaceId::new(InputIdentity::of_content(
                            &index.to_le_bytes(),
                        ))
                    })
                    .collect(),
            },
        },
    };
    let control_bytes = encode_record(&control).unwrap();
    let production_bytes = encode_record(&production).unwrap();
    writer
        .put(
            tables.namespaces().unwrap(),
            production.namespace.identity().digest(),
            &control_bytes,
        )
        .unwrap();
    writer
        .put(
            tables.namespaces().unwrap(),
            &location.key(),
            &production_bytes,
        )
        .unwrap();
    writer
        .put(tables.attestations().unwrap(), &location.key(), attestation)
        .unwrap();
    let bytes = (production.namespace.identity().digest().len()
        + control_bytes.len()
        + location.key().len()
        + production_bytes.len()
        + location.key().len()
        + attestation.len()) as u64;
    (production.namespace, bytes)
}
