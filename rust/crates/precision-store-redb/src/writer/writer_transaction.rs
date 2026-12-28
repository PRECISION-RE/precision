use redb::WriteTransaction;

/// Engine transaction and irreversible reserved-fill refusal state under one entrance.
pub(crate) struct WriterTransaction {
    pub(crate) transaction: WriteTransaction,
    pub(crate) reservation_incomplete: bool,
}
