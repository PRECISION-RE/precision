use precision_pass_host::{BudgetPayloadWriter, PassBudget, PassStop};
use precision_resource_bounds::ResourceBound;
use std::{fmt, io};

/// Record-capped streaming admission: the streamed record stays within `ResourceBound::ProjectRecordSize`.
#[derive(Debug)]
pub(super) struct BudgetWriter<'borrow, 'context> {
    payload: BudgetPayloadWriter<'borrow, 'context>,
    length: u64,
    pub failure: Option<PassStop>,
}

impl<'borrow, 'context> BudgetWriter<'borrow, 'context> {
    /// Writer that admits one record against `budget`.
    pub(super) fn new(budget: &'borrow mut PassBudget<'context>) -> Self {
        Self {
            payload: BudgetPayloadWriter::new(budget),
            length: 0,
            failure: None,
        }
    }
}

impl fmt::Write for BudgetWriter<'_, '_> {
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

impl BudgetWriter<'_, '_> {
    fn accept(&mut self, bytes: &[u8]) -> Result<(), PassStop> {
        let next = self.payload.budget().context().resources().checked_total(
            ResourceBound::ProjectRecordSize,
            self.length,
            bytes.len() as u64,
        )?;
        self.payload.accept(bytes)?;
        self.length = next;
        Ok(())
    }
}

impl io::Write for BudgetWriter<'_, '_> {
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
