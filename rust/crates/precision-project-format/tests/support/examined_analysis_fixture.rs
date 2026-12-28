#![cfg(test)]

use precision_binary_model::InputIdentity;
use precision_claims::{ExaminedNamespace, ExaminedNamespaceEntry, NamespaceId, ReadCertificate};
use precision_journal_model::{AnalysisRevision, Sequence};

pub(super) fn revision(incarnation: &[u8]) -> AnalysisRevision {
    AnalysisRevision {
        canonical: Sequence::new(3),
        incarnation: InputIdentity::of_content(incarnation),
        derived: Sequence::new(4),
        view: InputIdentity::of_content(b"view"),
    }
}

/// One inline namespace entry examined under `incarnation`.
pub(super) fn entry(namespace: &[u8], incarnation: &[u8]) -> ExaminedNamespaceEntry {
    ExaminedNamespaceEntry::Inline(
        ExaminedNamespace::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(namespace)))
            .read_revision(revision(incarnation))
            .reads(ReadCertificate::new(Vec::new()))
            .references(Vec::new())
            .build(),
    )
}

/// The entries of the canonical analysis, in strict namespace order.
pub(super) fn ordered_entries(incarnation: &[u8]) -> Vec<ExaminedNamespaceEntry> {
    let mut entries = vec![entry(b"alpha", incarnation), entry(b"beta", incarnation)];
    entries.sort_by_key(ExaminedNamespaceEntry::namespace);
    entries
}
