use precision_binary_model::{InputIdentity, Machine};
use precision_pass_host::PassBudget;
use sha2::{Digest, Sha256};

use super::{
    FunctionBodyContentIdentity, FunctionBodyContentInput,
    constants::{CONTENT_DOMAIN, CONTENT_SCHEMA},
};
use crate::traversal::BYTE_CHUNK_SIZE;
use crate::{FunctionBodyBacking, FunctionBodyContentError};

pub(super) fn identity(
    input: &FunctionBodyContentInput<'_, '_, '_>,
    backing: &[FunctionBodyBacking<'_>],
    budget: &mut PassBudget<'_>,
) -> Result<FunctionBodyContentIdentity, FunctionBodyContentError> {
    let mut hash = Sha256::new();
    hash.update((CONTENT_DOMAIN.len() as u64).to_le_bytes());
    hash.update(CONTENT_DOMAIN);
    hash.update(CONTENT_SCHEMA.to_le_bytes());
    match input.machine {
        Machine::I386 => {
            hash.update((b"i386".len() as u64).to_le_bytes());
            hash.update(b"i386");
        }
        Machine::Other(number) => {
            hash.update((b"other".len() as u64).to_le_bytes());
            hash.update(b"other");
            hash.update(number.to_le_bytes());
        }
    }
    hash.update(input.mode.get().to_le_bytes());
    let origin = input
        .body
        .ranges()
        .next()
        .ok_or(FunctionBodyContentError::Coverage)?
        .start()
        .get();
    hash.update((input.entry.get() - origin).to_le_bytes());
    hash.update((input.body.ranges().len() as u64).to_le_bytes());
    for range in input.body.ranges() {
        budget.checkpoint()?;
        hash.update((range.start().get() - origin).to_le_bytes());
        hash.update(range.length().to_le_bytes());
    }
    for piece in backing {
        for chunk in piece.bytes.chunks(BYTE_CHUNK_SIZE) {
            budget.checkpoint()?;
            hash.update(chunk);
        }
    }
    budget.checkpoint()?;
    Ok(FunctionBodyContentIdentity(InputIdentity::from_digest(
        hash.finalize().into(),
    )))
}
