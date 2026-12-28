use super::super::error::ReservedStringError;
#[cfg(test)]
use precision_operations::{NativeProducerError, OperationError};
#[cfg(test)]
use precision_pass_host::PassStop;
#[cfg(test)]
use precision_resource_bounds::ResourceRunOwner;
use precision_resource_bounds::{ResourceRunError, ResourceText};
use std::borrow::BorrowMut;
use std::fmt::{self, Write as _};

/// Single-pass diagnostic formatting into its original opaque prepaid backing.
#[derive(Debug, bon::Builder)]
pub(super) struct ReservedStringWriter<T = ResourceText> {
    text: T,
    failure: Option<ResourceRunError>,
}

impl ReservedStringWriter {
    #[cfg(test)]
    pub(super) fn format(
        self,
        diagnostic: impl fmt::Display,
        owner: &ResourceRunOwner,
    ) -> Result<String, OperationError> {
        owner
            .complete_text(self.prepare(diagnostic)?)
            .map_err(NativeProducerError::from)
            .map_err(Into::into)
    }
}

impl<T: BorrowMut<ResourceText>> ReservedStringWriter<T> {
    pub(super) fn prepare(
        mut self,
        diagnostic: impl fmt::Display,
    ) -> Result<T, ReservedStringError> {
        let formatted = write!(self, "{diagnostic}");
        if let Some(cause) = self.failure {
            return Err(ReservedStringError::Resource(cause));
        }
        formatted.map_err(ReservedStringError::Format)?;
        Ok(self.text)
    }
}

impl<T: BorrowMut<ResourceText>> fmt::Write for ReservedStringWriter<T> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        match self.text.borrow_mut().append(text) {
            Ok(()) => Ok(()),
            Err(cause) => {
                self.failure.get_or_insert(cause);
                Err(fmt::Error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::test_support::long_public_refusal;
    use super::super::NativeProjectionAdmission;
    use super::*;
    use crate::ErrorCodes;
    use precision_pass_host::PassBudget;
    use precision_resource_bounds::{ResourceBound, ResourceBounds};
    use std::sync::Arc;

    #[test]
    fn prepared_text_formats_once_and_survives_original_memory_exhaustion() {
        use std::cell::Cell;
        struct Once<'a>(&'a Cell<usize>);
        impl std::fmt::Display for Once<'_> {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.set(self.0.get() + 1);
                assert_eq!(self.0.get(), 1);
                formatter.write_str("complete diagnostic")
            }
        }
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(64)
            .pass_memory_bytes(64)
            .build();
        let (owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        let backing = budget
            .reserve_payload_bound(ResourceBound::ProjectRecordSize)
            .unwrap()
            .into_text()
            .unwrap();
        let calls = Cell::new(0);
        let prepared = ReservedStringWriter::builder()
            .text(backing)
            .build()
            .prepare(Once(&calls))
            .unwrap();
        assert_eq!(calls.get(), 1);
        assert!(matches!(
            budget.charge_payload(1),
            Err(PassStop::Bound(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 64,
                    attempted: 65,
                }
            ))
        ));
        assert_eq!(
            owner.complete_text(prepared).unwrap(),
            "complete diagnostic"
        );
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn exact_prepaid_diagnostic_capacity_covers_the_actual_returned_allocation() {
        let original = long_public_refusal();
        let expected = ErrorCodes::public_message(&original);
        let message_bytes = expected.len() as u64;
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(message_bytes)
            .pass_memory_bytes(message_bytes + 32)
            .build();
        let (owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        budget.charge_payload(32).unwrap();
        let mut reservation = None;
        let backing = allocation_counter::measure(|| {
            reservation = Some(
                budget
                    .reserve_payload_bound(ResourceBound::ProjectRecordSize)
                    .unwrap()
                    .into_text()
                    .unwrap(),
            );
        });
        assert_eq!(backing.count_total, 1);
        assert_eq!(backing.bytes_total, message_bytes);
        assert!(matches!(budget.charge_payload(1),
            Err(precision_pass_host::PassStop::Bound(precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory, limit, attempted,
            })) if limit == message_bytes + 32 && attempted == message_bytes + 33));
        let mut actual = None;
        let formatting = allocation_counter::measure(|| {
            actual = Some(
                ReservedStringWriter::builder()
                    .text(reservation.take().unwrap())
                    .build()
                    .format(ErrorCodes::diagnostic(&original), &owner)
                    .unwrap(),
            );
        });
        assert_eq!(formatting.count_total, 0);
        assert_eq!(formatting.bytes_total, 0);
        let actual = actual.unwrap();
        assert_eq!(actual, expected);
        eprintln!(
            "diagnostic bytes={} actual capacity={} prepaid={} sibling=32",
            actual.len(),
            actual.capacity(),
            message_bytes
        );
        assert!(actual.capacity() as u64 <= message_bytes);
    }
    #[test]
    fn formatting_failure_retains_the_actual_formatter_cause() {
        struct Refuses;
        impl std::fmt::Display for Refuses {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("prefix")?;
                Err(std::fmt::Error)
            }
        }
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(64)
            .build();
        let (owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        let text = budget
            .reserve_payload_bound(ResourceBound::ProjectRecordSize)
            .unwrap()
            .into_text()
            .unwrap();
        let refusal = ReservedStringWriter::builder()
            .text(text)
            .build()
            .format(Refuses, &owner)
            .unwrap_err();
        assert!(matches!(
            refusal,
            OperationError::NativeProducer(NativeProducerError::DiagnosticFormat(std::fmt::Error))
        ));
    }

    #[test]
    fn swallowed_formatter_failures_preserve_the_first_original_capacity_cause() {
        struct Continues;
        impl std::fmt::Display for Continues {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let _ = formatter.write_str("first refusal");
                let _ = formatter.write_str("later longer refusal");
                Ok(())
            }
        }
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(3)
            .build();
        let (owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        let text = budget
            .reserve_payload_bound(ResourceBound::ProjectRecordSize)
            .unwrap()
            .into_text()
            .unwrap();
        let refusal = ReservedStringWriter::builder()
            .text(text)
            .build()
            .format(Continues, &owner)
            .unwrap_err();
        let response = ErrorCodes::of(refusal);
        assert_eq!(response.code, connectrpc::ErrorCode::ResourceExhausted);
        assert_eq!(
            super::super::super::test_support::bound(&response),
            &precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordSize,
                limit: 3,
                attempted: 13,
            }
        );
    }
}
