//! Drift is an output that differs from the confirmed output under unchanged inputs; changed inputs set a baseline.

use crate::derived::{PendingCause, drift_cause};
use precision_binary_model::InputIdentity;

fn digest(content: &[u8]) -> InputIdentity {
    InputIdentity::of_content(content)
}

#[test]
fn an_observed_output_equal_to_the_confirmed_output_is_not_drift() {
    assert_eq!(drift_cause(digest(b"rows"), digest(b"rows"), true), None);
}

#[test]
fn a_differing_output_under_unchanged_inputs_is_drift_naming_both_digests() {
    assert_eq!(
        drift_cause(digest(b"confirmed"), digest(b"observed"), true),
        Some(PendingCause::Drift {
            confirmed: digest(b"confirmed"),
            observed: digest(b"observed"),
        })
    );
}

#[test]
fn a_differing_output_under_changed_inputs_is_the_new_baseline_not_drift() {
    assert_eq!(
        drift_cause(digest(b"confirmed"), digest(b"observed"), false),
        None
    );
}
