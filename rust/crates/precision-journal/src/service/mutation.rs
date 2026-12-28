use precision_store::Store;

use super::journal::Journal;
use crate::constants::MATERIALIZED_KEY;
use crate::error::JournalError;
use crate::tables::{last_sequence, read_watermark};

impl<S: Store> Journal<S> {
    /// Reads the committed view protected by this untouched write transaction.
    ///
    /// A write transaction excludes concurrent commits. A snapshot opened after
    /// it therefore has the same rows before staging, with the same catalogue
    /// traversal and admission behavior as the reader that issued the revision.
    pub(super) fn read_before_mutation(
        &self,
        _writer: &S::Writer,
    ) -> Result<S::Reader, JournalError> {
        Ok(self.store.read()?)
    }

    /// Opens a mutation snapshot only after every durable entry reaches the tree.
    pub(super) fn writer_for_mutation(&self) -> Result<S::Writer, JournalError> {
        let writer = self.store.write()?;
        let materialized = read_watermark(&writer, MATERIALIZED_KEY, &self.bounds)?;
        let through = last_sequence(&writer, &self.bounds)?;
        if materialized < through {
            return Err(JournalError::NotMaterialized {
                sequence: materialized.next().ok_or(JournalError::SequenceExhausted)?,
            });
        }
        if materialized > through {
            return Err(JournalError::WatermarkBeyondHistory {
                key: MATERIALIZED_KEY.to_vec(),
                watermark: materialized,
                through,
            });
        }
        Ok(writer)
    }
}
