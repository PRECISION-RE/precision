use crate::support::{TestOperations, Workspace, human};
use precision_attribution::TrackingLevel;
use precision_binary_model::BitCount;
use precision_claims::{
    Claim, ClaimContent, DataTypeAssertion, Element, EvidenceClass, FactValue, Producer,
    ProducerName, ProducerVersion, SourceClass,
};
use precision_journal::{ClaimEdit, EntityEdit};
use precision_operations::OperationsConfig;
use precision_types::{FieldIndex, TypeId};

pub(crate) fn target() -> Element {
    Element::Type {
        type_id: TypeId::from_digest([7; 32]),
    }
}
pub(crate) fn field(index: u32, bits: u64) -> FactValue {
    FactValue::DataType {
        assertion: DataTypeAssertion::FieldSize {
            index: FieldIndex::new(index),
            bits: BitCount::new(bits),
        },
    }
}
/// The claim of `original` restated by another producer name, version and evidence class.
pub(crate) fn restated(
    original: &ClaimContent,
    producer: &str,
    version: &str,
    evidence: EvidenceClass,
) -> Claim {
    Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(original.element())
            .value(original.value().clone())
            .source(original.source())
            .producer(
                Producer::builder()
                    .name(ProducerName::new(producer).unwrap())
                    .version(ProducerVersion::new(version).unwrap())
                    .build(),
            )
            .attribution(original.attribution().clone())
            .evidence(evidence)
            .decision(original.decision().unwrap().clone())
            .build()
            .unwrap(),
    )
}

pub(crate) fn seeded(workspace: &Workspace, level: TrackingLevel) -> TestOperations {
    let operations =
        workspace.operations_with(OperationsConfig::builder().tracking_level(level).build());
    let claims = [("alice", 8), ("bob", 16)].map(|(author, bits)| {
        Claim::new(
            ClaimContent::builder()
                .bounds(&precision_resource_bounds::ResourceBounds::default())
                .element(target())
                .value(field(0, bits))
                .source(SourceClass::HumanDecision)
                .producer(
                    Producer::builder()
                        .name(ProducerName::new("imported-human-source").unwrap())
                        .version(ProducerVersion::new("1").unwrap())
                        .build(),
                )
                .attribution(TrackingLevel::Complete.project(&human("import", author)))
                .evidence(EvidenceClass::Exact)
                .build()
                .unwrap(),
        )
    });
    operations
        .project()
        .append(
            TrackingLevel::Complete.project(&human("import", "operator")),
            vec![EntityEdit::new(
                target(),
                claims.into_iter().map(ClaimEdit::assert).collect(),
            )],
        )
        .unwrap()
        .continue_value()
        .expect("conflict fixture append completed");
    operations
}

/// Equality projection of a conflict listing: every listed field, with an unreadable history never equal to a
/// complete one.
pub(crate) type ListingState = Vec<(
    precision_claims::ConflictId,
    Option<precision_operations::CurrentConflict>,
    Vec<precision_operations::ReviewedConflict>,
    bool,
)>;

pub(crate) fn listing_state(details: &[precision_operations::ConflictDetails]) -> ListingState {
    details
        .iter()
        .map(|item| {
            (
                item.id(),
                item.current().cloned(),
                item.reviews().to_vec(),
                item.history_refusal().is_some(),
            )
        })
        .collect()
}

/// The journal refusal at the root of an operation failure, found through its error chain.
pub(crate) fn journal_error(
    failure: &precision_operations::OperationError,
) -> Option<&precision_journal::JournalError> {
    let mut current: &(dyn std::error::Error + 'static) = failure;
    loop {
        if let Some(journal) = current.downcast_ref::<precision_journal::JournalError>() {
            return Some(journal);
        }
        current = current.source()?;
    }
}
