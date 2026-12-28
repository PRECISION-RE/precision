use super::PassBudget;
use crate::PassStop;
use std::{fmt, io};

/// Streams text or bytes into cumulative pass memory; it debits no entry count and no record bound.
#[derive(Debug)]
pub struct BudgetPayloadWriter<'budget, 'context> {
    budget: &'budget mut PassBudget<'context>,
    failure: Option<PassStop>,
}

impl<'budget, 'context> BudgetPayloadWriter<'budget, 'context> {
    /// Writer that charges every accepted byte to `budget`.
    pub fn new(budget: &'budget mut PassBudget<'context>) -> Self {
        Self {
            budget,
            failure: None,
        }
    }

    /// Budget that every accepted byte is charged to.
    pub fn budget(&self) -> &PassBudget<'context> {
        self.budget
    }

    /// Charges `bytes` to cumulative pass memory only, with no entry count.
    ///
    /// # Errors
    ///
    /// A spent deadline or exceeded cumulative memory bound.
    pub fn accept(&mut self, bytes: &[u8]) -> Result<(), PassStop> {
        self.budget.charge_payload(bytes.len())
    }

    /// Removes the refusal that stopped the stream, if any.
    pub fn take_failure(&mut self) -> Option<PassStop> {
        self.failure.take()
    }
}

impl fmt::Write for BudgetPayloadWriter<'_, '_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        match self.accept(text.as_bytes()) {
            Ok(()) => Ok(()),
            Err(cause) => {
                self.failure = Some(cause);
                Err(fmt::Error)
            }
        }
    }
}

impl io::Write for BudgetPayloadWriter<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.accept(bytes) {
            Ok(()) => Ok(bytes.len()),
            Err(cause) => {
                self.failure = Some(cause);
                Err(io::ErrorKind::Other.into())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Deadline;
    use precision_resource_bounds::{
        BoundRole, ResourceBound, ResourceBoundError, ResourceBounds, ResourceRunOwner,
    };
    use std::io::Write as _;

    fn context(bounds: &ResourceBounds) -> crate::PassContext {
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let owner = ResourceRunOwner::builder()
            .bounds(bounds)
            .declarations(&declarations)
            .build();
        crate::PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_now(bounds.pass_time_budget()))
            .build()
    }

    #[test]
    fn text_chunks_accumulate_until_the_pass_memory_bound_refuses_the_next_chunk() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(10).build();
        let context = context(&bounds);
        let mut budget = PassBudget::new(&context);
        let mut writer = BudgetPayloadWriter::new(&mut budget);
        fmt::Write::write_str(&mut writer, "abcd").unwrap();
        fmt::Write::write_str(&mut writer, "efg").unwrap();
        assert!(fmt::Write::write_str(&mut writer, "hijk").is_err());
        assert!(matches!(
            writer.take_failure(),
            Some(PassStop::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 10,
                ..
            }))
        ));
        assert!(writer.take_failure().is_none());
    }

    #[test]
    fn byte_writes_report_the_refusal_as_an_io_error_and_keep_its_cause() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(4).build();
        let context = context(&bounds);
        let mut budget = PassBudget::new(&context);
        let mut writer = BudgetPayloadWriter::new(&mut budget);
        assert_eq!(writer.write(&[0; 4]).unwrap(), 4);
        let error = writer.write(&[0]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert!(matches!(
            writer.take_failure(),
            Some(PassStop::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 4,
                attempted: 5,
            }))
        ));
    }

    #[test]
    fn accepted_bytes_debit_payload_only_and_no_logical_entry() {
        let bounds = ResourceBounds::builder().entry_count(1).build();
        let context = context(&bounds);
        let mut budget = PassBudget::new(&context);
        {
            let mut writer = BudgetPayloadWriter::new(&mut budget);
            writer.write_all(b"payload").unwrap();
            fmt::Write::write_str(&mut writer, "more").unwrap();
            assert!(writer.take_failure().is_none());
        }
        budget.charge_entries(1).unwrap();
    }
}
