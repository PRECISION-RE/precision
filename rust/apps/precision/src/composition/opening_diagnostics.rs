use std::error::Error;

use precision_project::{MergeDriverOutcome, OpenReport};
use precision_version_control::MergeDriverRegistration;

use crate::output;

/// Reports the recoverable refusals of a project file and the state of the merge driver on the diagnostic channel.
///
/// A customised merge driver entry is reported at every opening, since git keeps running it until the user changes it.
/// A merge driver that could not be registered is reported with its complete cause.
pub(crate) fn report_opening_refusals(report: &OpenReport) {
    match report.merge_driver() {
        Some(MergeDriverOutcome::Registered(MergeDriverRegistration::Customised { driver })) => {
            output::notice(&format!(
                "warning: the merge driver entry of the repository is not Precision's and is kept: {driver}"
            ));
        }
        Some(MergeDriverOutcome::Registered(MergeDriverRegistration::Refreshed { previous })) => {
            output::notice(&format!(
                "the merge driver entry of the repository named {previous}; it names this binary now"
            ));
        }
        Some(MergeDriverOutcome::Failed(failure)) => {
            output::notice(&format!("warning: {}", cause_chain(failure)));
        }
        Some(MergeDriverOutcome::Registered(
            MergeDriverRegistration::Registered | MergeDriverRegistration::Current,
        ))
        | None => {}
    }
    for refused in report.rejected() {
        output::notice(&format!(
            "warning: project file {} was refused: {}",
            refused.path(),
            cause_chain(refused.reason())
        ));
    }
    for issue in report.review_evidence_issues() {
        output::notice(&format!("warning: {}", cause_chain(issue)));
    }
}

/// The message of `error` followed by the message of each of its sources, joined by `: `.
fn cause_chain(error: &dyn Error) -> String {
    let mut chain = error.to_string();
    let mut cause = error.source();
    while let Some(source) = cause {
        chain.push_str(": ");
        chain.push_str(&source.to_string());
        cause = source.source();
    }
    chain
}
