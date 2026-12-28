//! The Selection witness of a read certificate names what is selected, never who selected it.

use precision_attribution::TrackingLevel;
use precision_claims::ReadSelector;

use super::support::{select_request, select_request_by};
use crate::common::native_publication::native_fixture;
use crate::common::{Project, attribution};

#[test]
fn reselecting_the_same_analysis_under_another_attribution_keeps_the_selection_witness() {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    let recipe = fixture.recipe.clone();
    let witness = |project: &Project| {
        fixture
            .certificate(
                &project
                    .journal
                    .arbitration_snapshot()
                    .unwrap()
                    .continue_value()
                    .expect("snapshot completed"),
                &[ReadSelector::Selection],
            )
            .unwrap()
            .observations()
            .to_vec()
    };
    project
        .journal
        .append(&select_request(&recipe))
        .unwrap()
        .continue_value()
        .expect("selection completed");
    let selected = witness(&project);

    project
        .journal
        .append(&select_request_by(
            &recipe,
            &attribution(TrackingLevel::Complete, "console", "another-operator"),
        ))
        .unwrap()
        .continue_value()
        .expect("selection completed");

    assert_eq!(
        witness(&project),
        selected,
        "the same analysis selected by someone else is the same thing read"
    );
}

#[test]
fn selecting_another_analysis_changes_the_selection_witness() {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    let witness = |project: &Project| {
        fixture
            .certificate(
                &project
                    .journal
                    .arbitration_snapshot()
                    .unwrap()
                    .continue_value()
                    .expect("snapshot completed"),
                &[ReadSelector::Selection],
            )
            .unwrap()
            .observations()
            .to_vec()
    };
    let empty = witness(&project);

    project
        .journal
        .append(&select_request(&fixture.recipe))
        .unwrap()
        .continue_value()
        .expect("selection completed");

    assert_ne!(witness(&project), empty);
}
