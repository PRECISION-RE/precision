use std::error::Error;

use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceRunError};
use thiserror::Error;

/// Why a pass stopped before it produced its output.
#[derive(Debug, Error)]
pub enum PassStop {
    /// The pass observed that its time budget is spent.
    #[error("the time budget is spent")]
    DeadlineReached,
    /// The pass reached a resource bound.
    #[error("the pass reached a resource bound")]
    Bound(#[from] ResourceBoundError),
    /// The checked run refused an undeclared access or invalid resource role.
    #[error("the checked run refused a resource access")]
    ResourceAdmission(#[source] ResourceRunError),
    /// The pass failed for a reason of its own.
    #[error("the pass failed")]
    Failed(#[source] Box<dyn Error + Send + Sync>),
}

impl From<ResourceRunError> for PassStop {
    fn from(cause: ResourceRunError) -> Self {
        match cause {
            ResourceRunError::Resource(cause) => Self::Bound(cause),
            ResourceRunError::Stopped {
                bound: ResourceBound::PassTimeBudget,
            } => Self::DeadlineReached,
            cause => Self::ResourceAdmission(cause),
        }
    }
}

impl From<precision_resource_bounds::ProducerMemoryBindingError<PassStop>> for PassStop {
    fn from(cause: precision_resource_bounds::ProducerMemoryBindingError<PassStop>) -> Self {
        match cause {
            precision_resource_bounds::ProducerMemoryBindingError::Stopped(stop) => stop,
            precision_resource_bounds::ProducerMemoryBindingError::Resource(error) => error.into(),
            other => Self::failed(other),
        }
    }
}

impl PassStop {
    /// The stop of a pass that failed with `error`.
    pub fn failed(error: impl Error + Send + Sync + 'static) -> Self {
        Self::Failed(Box::new(error))
    }
}

#[cfg(test)]
mod tests {
    use precision_resource_bounds::ResourceBound;

    use super::*;

    #[test]
    fn resource_stop_exposes_the_immediate_typed_cause_and_all_fields() {
        let cases = [
            ResourceBoundError::LimitReached {
                bound: ResourceBound::EntryCount,
                limit: 7,
                attempted: 8,
            },
            ResourceBoundError::AccountingOverflow {
                bound: ResourceBound::PassMemory,
                current: u64::MAX,
                additional: 1,
            },
        ];
        for cause in cases {
            let stop = PassStop::from(cause);
            assert_eq!(
                stop.source()
                    .unwrap()
                    .downcast_ref::<ResourceBoundError>()
                    .unwrap(),
                &cause
            );
        }
    }

    fn chain_messages(error: &dyn Error) -> Vec<String> {
        let mut messages = vec![error.to_string()];
        let mut current = error.source();
        while let Some(source) = current {
            messages.push(source.to_string());
            current = source.source();
        }
        messages
    }

    #[test]
    fn each_cause_appears_once_in_the_chain_of_its_stop() {
        let bound = ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectRecordSize,
            limit: 1024,
            attempted: 2048,
        };
        let undeclared = ResourceRunError::Undeclared {
            bound: ResourceBound::InputSize,
        };
        let cases = [
            (PassStop::from(bound), bound.to_string()),
            (PassStop::from(undeclared), undeclared.to_string()),
            (
                PassStop::failed(std::io::Error::other("probe refused its input")),
                "probe refused its input".to_owned(),
            ),
        ];
        for (stop, cause_text) in cases {
            let occurrences = chain_messages(&stop)
                .iter()
                .filter(|message| message.contains(&cause_text))
                .count();
            assert_eq!(occurrences, 1, "cause chain of `{stop}`");
        }
    }

    #[test]
    fn declaration_failures_preserve_the_exact_checked_run_cause() {
        for cause in [
            ResourceRunError::Undeclared {
                bound: ResourceBound::InputSize,
            },
            ResourceRunError::IdentityRequired {
                bound: ResourceBound::PassMemory,
            },
            ResourceRunError::Stopped {
                bound: ResourceBound::QueueLength,
            },
        ] {
            let stop = PassStop::from(cause);
            assert!(matches!(stop, PassStop::ResourceAdmission(actual) if actual == cause));
            assert_eq!(
                stop.source().unwrap().downcast_ref::<ResourceRunError>(),
                Some(&cause)
            );
        }
        assert!(matches!(
            PassStop::from(ResourceRunError::Stopped {
                bound: ResourceBound::PassTimeBudget
            }),
            PassStop::DeadlineReached
        ));
    }
}
