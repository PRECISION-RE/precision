use crate::schema::FamilyRole;

/// One key and value to write into one family role of a namespace's generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    role: FamilyRole,
    key: Vec<u8>,
    value: Vec<u8>,
}

impl Row {
    /// Row of `role` under `key` with `value`.
    pub(crate) const fn new(role: FamilyRole, key: Vec<u8>, value: Vec<u8>) -> Self {
        Self { role, key, value }
    }

    /// Family role the row is written to.
    pub(crate) const fn role(&self) -> FamilyRole {
        self.role
    }

    /// Row key.
    pub(crate) fn key(&self) -> &[u8] {
        &self.key
    }

    /// Row value.
    pub(crate) fn value(&self) -> &[u8] {
        &self.value
    }
}
