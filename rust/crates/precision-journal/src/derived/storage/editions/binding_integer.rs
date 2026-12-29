use std::ops::ControlFlow;

use precision_decimal_integer::{DecimalText, MAX_SAFE_JSON_INTEGER, decimal_string};
use precision_wire_model::{NodeVisitor, WireValue};
use serde::{Serialize, Serializer};

/// An unsigned component of a page binding, independent of stored row formats.
///
/// Existing cursors bind safe values as JSON numbers. Larger values have no prior
/// binding and use exact decimal text so adjacent limits remain distinguishable.
#[derive(Debug)]
pub(super) struct BindingInteger(u64);

impl BindingInteger {
    pub(super) const fn new(value: u64) -> Self {
        Self(value)
    }

    fn fits_number(&self) -> bool {
        i128::from(self.0) <= MAX_SAFE_JSON_INTEGER
    }
}

impl WireValue for BindingInteger {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        if self.fits_number() {
            self.0.visit_root(visitor)
        } else {
            DecimalText::new(self.0).visit_root(visitor)
        }
    }
}

impl Serialize for BindingInteger {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.fits_number() {
            serializer.serialize_u64(self.0)
        } else {
            decimal_string::serialize(&self.0, serializer)
        }
    }
}
