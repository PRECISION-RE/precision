use std::time::Duration;

use thiserror::Error;

use super::pass_stop::PassStop;
use crate::record::RecordError;
use crate::selection::PassRefusal;

/// How a pass run failed.
#[derive(Debug, Error)]
pub enum PassFailureKind {
    /// The selection did not admit the run; the pass never started.
    #[error("not admitted: {0}")]
    NotAdmitted(#[from] PassRefusal),
    /// The in-flight record failed; the pass either never started or its note could not be cleared.
    #[error("{0}")]
    InFlightRecord(#[from] RecordError),
    /// The pass panicked; the panic was contained.
    #[error("panicked: {message}")]
    Panicked {
        /// The text the panic carried.
        message: String,
    },
    /// The pass spent more time than its budget, whether it stopped itself or finished late.
    #[error("exceeded its time budget of {budget:?} after {elapsed:?}")]
    BudgetExceeded {
        /// The time allowed.
        budget: Duration,
        /// The time the run took.
        elapsed: Duration,
    },
    /// The pass stopped on a bound or a failure of its own.
    #[error("stopped: {0}")]
    Stopped(#[source] PassStop),
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;

    #[test]
    fn record_failure_exposes_the_immediate_record_and_its_native_cause() {
        let failure = PassFailureKind::from(RecordError::write_failed(std::io::Error::from(
            std::io::ErrorKind::PermissionDenied,
        )));
        let record = failure
            .source()
            .unwrap()
            .downcast_ref::<RecordError>()
            .unwrap();
        let native = record
            .source()
            .unwrap()
            .downcast_ref::<std::io::Error>()
            .unwrap();
        assert_eq!(native.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(failure.to_string(), record.to_string());
    }
}
