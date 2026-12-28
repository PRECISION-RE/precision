use std::cell::Cell;
use std::io::{Error, ErrorKind};
use std::ops::ControlFlow;

use sha2::{Digest, Sha256};

use super::IdentityInteger;
use crate::claims::IdHasher;

#[derive(Debug)]
struct RefusingInteger<'calls> {
    refuse_length: bool,
    appends: &'calls Cell<usize>,
}

impl IdentityInteger for RefusingInteger<'_> {
    type Error = Error;
    type Stop = ();

    fn signed_bytes_len(&self) -> Result<ControlFlow<(), u64>, Self::Error> {
        if self.refuse_length {
            Err(ErrorKind::TimedOut.into())
        } else {
            Ok(ControlFlow::Continue(1))
        }
    }

    fn append_signed_bytes(self, digest: &mut Sha256) -> Result<ControlFlow<()>, Self::Error> {
        self.appends.set(self.appends.get() + 1);
        digest.update([1]);
        Err(ErrorKind::WouldBlock.into())
    }
}

#[test]
fn a_length_refusal_precedes_any_byte_request() {
    let appends = Cell::new(0);
    let mut hasher = IdHasher::new("integer-source-refusal");
    let error = hasher
        .integer_from(RefusingInteger {
            refuse_length: true,
            appends: &appends,
        })
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::TimedOut);
    assert_eq!(appends.get(), 0);
}

#[test]
fn a_byte_refusal_survives_after_the_declared_field_bytes_arrive() {
    let appends = Cell::new(0);
    let mut hasher = IdHasher::new("integer-source-refusal");
    let error = hasher
        .integer_from(RefusingInteger {
            refuse_length: false,
            appends: &appends,
        })
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
    assert_eq!(appends.get(), 1);
}
