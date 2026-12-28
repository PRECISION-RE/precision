//! The vendored validation file is the file of the pinned revision, byte for byte.

use sha2::{Digest, Sha256};

use crate::support::contract_root;

/// Revision of bufbuild/protovalidate the validation file was taken from.
const REVISION: &str = "d06a71c9ba254a56c10a7085e1dd44d33cedeb56";

/// SHA-256 of `proto/protovalidate/buf/validate/validate.proto` at that revision.
const SHA256: &str = "27e32fd4f04c45c6f7d7f5b4fc2d8a480d2023558258a6b569bd3e687808c02a";

#[test]
fn the_vendored_validation_file_is_the_file_of_the_pinned_revision() {
    let bytes = std::fs::read(contract_root().join("buf/validate/validate.proto")).unwrap();

    let digest = base16ct::lower::encode_string(&Sha256::digest(&bytes));

    assert_eq!(digest, SHA256, "the file differs from revision {REVISION}");
}
