use crate::common::native_publication::native_fixture;
use crate::common::{Project, person};
use precision_binary_model::InputIdentity;
use precision_journal::{
    AnalysisRevisionConflict, AppendRequest, JournalError, ManifestEdit, PublicationOutcome,
};

#[test]
fn canonical_mutations_admit_the_complete_view_before_any_edit_or_no_op() {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let reads = fixture.certificate(&before, &[]).unwrap();
    let capability = project
        .journal
        .register_native_producer(fixture.recipe)
        .unwrap();
    assert!(matches!(
        project
            .journal
            .publish_namespace_fixture(
                &capability,
                before.revision(),
                Vec::new(),
                reads,
                fixture.qualification,
                &precision_journal::PublicationResources::builder()
                    .producer(&fixture.run)
                    .build(),
            )
            .unwrap()
            .continue_value()
            .expect("publication completed"),
        PublicationOutcome::Stored { .. }
    ));
    let current = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(before.sequence(), current.sequence());
    assert_ne!(before.revision().derived, current.revision().derived);
    for edits in [
        Vec::new(),
        vec![ManifestEdit::add_input(InputIdentity::of_content(
            b"guarded-input",
        ))],
    ] {
        let request = AppendRequest::builder()
            .attribution(person())
            .edits(Vec::new())
            .manifest_edits(edits)
            .expected_analysis_revision(before.revision())
            .build();
        let failure = project.journal.append(&request).unwrap_err();
        assert!(matches!(&failure, JournalError::AnalysisViewChanged(_)));
        let conflict = std::error::Error::source(&failure)
            .unwrap()
            .downcast_ref::<AnalysisRevisionConflict>()
            .unwrap();
        assert_eq!(conflict.expected, before.revision());
        assert_eq!(conflict.actual, current.revision());
        assert_eq!(
            project
                .journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot completed")
                .revision(),
            current.revision()
        );
    }
    let request = AppendRequest::builder()
        .attribution(person())
        .edits(Vec::new())
        .manifest_edits(vec![ManifestEdit::add_input(InputIdentity::of_content(
            b"guarded-input",
        ))])
        .expected_analysis_revision(current.revision())
        .build();
    project
        .journal
        .append(&request)
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert_eq!(
        project.journal.last_sequence().unwrap(),
        current.sequence().next().unwrap()
    );
}
