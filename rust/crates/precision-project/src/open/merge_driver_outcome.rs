use precision_version_control::MergeDriverRegistration;

use super::error::MergeDriverRegistrationFailure;

/// What opening did about the merge driver of the repository.
#[derive(Debug, Clone)]
pub enum MergeDriverOutcome {
    /// The registration completed with the effect it reports.
    Registered(MergeDriverRegistration),
    /// The registration could not complete; the project stays open without the driver.
    Failed(MergeDriverRegistrationFailure),
}
