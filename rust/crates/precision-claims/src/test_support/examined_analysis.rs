use crate::{
    ExaminedAnalysis, ExaminedNamespace, ExaminedNamespaceEntry, NamespaceId, ReadCertificate,
};
use precision_binary_model::InputIdentity;
use precision_journal_model::{AnalysisRevision, Sequence};

pub(crate) fn examined_analysis() -> ExaminedAnalysis {
    let revision = AnalysisRevision::builder()
        .canonical(Sequence::NONE)
        .incarnation(InputIdentity::of_content(b"examined-test-store"))
        .derived(Sequence::NONE)
        .view(InputIdentity::of_content(b"examined-test-view"))
        .build();
    let mut namespaces: Vec<_> = [b"first".as_slice(), b"second".as_slice()]
        .into_iter()
        .map(|name| {
            ExaminedNamespaceEntry::Inline(
                ExaminedNamespace::builder()
                    .namespace(NamespaceId::new(InputIdentity::of_content(name)))
                    .read_revision(revision)
                    .reads(ReadCertificate::new(Vec::new()))
                    .references(Vec::new())
                    .build(),
            )
        })
        .collect();
    namespaces.sort_by_key(ExaminedNamespaceEntry::namespace);
    ExaminedAnalysis::builder()
        .revision(revision)
        .namespaces(namespaces)
        .build()
}
