use std::fmt;

use super::TableNameError;

/// Validated nonempty UTF-8 table identity borrowed from its owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TableName<'name>(&'name str);

impl<'name> TableName<'name> {
    /// Validates a borrowed identity without allocating or retaining its source.
    ///
    /// # Errors
    /// Returns [`TableNameError::Empty`] for an empty identity.
    pub const fn new(name: &'name str) -> Result<Self, TableNameError> {
        if name.is_empty() {
            Err(TableNameError::Empty)
        } else {
            Ok(Self(name))
        }
    }

    /// Borrowed identity text.
    #[must_use]
    pub const fn as_str(&self) -> &'name str {
        self.0
    }
}

impl fmt::Display for TableName<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{TableName, TableNameError};

    #[test]
    fn empty_identity_is_refused_without_retaining_text() {
        assert_eq!(TableName::new(""), Err(TableNameError::Empty));
    }

    #[test]
    fn dynamic_identity_borrows_exact_text() {
        let owned = String::from("family/namespace");
        let identity = TableName::new(&owned).unwrap();
        assert_eq!(identity.as_str(), owned);
        assert_eq!(identity.as_str().as_ptr(), owned.as_ptr());
    }
}
