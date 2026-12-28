use std::ops::ControlFlow;

use precision_wire_model::{
    Projection, ProjectionVisitError, ScratchGrant, SourceContext, WireNode, WireSequence,
    projection_checkpoint, try_visit_elements,
};
use sha2::{Digest, Sha256};

use super::integer_error::IntegerIdentityError;
use crate::claims::identity_integer::IdentityInteger;

/// Scoped identity consumer of an already validated canonical integer sequence.
#[derive(Debug)]
pub(super) struct IntegerIdentity<'source, 'account> {
    sequence: &'source dyn WireSequence,
    context: SourceContext<'account>,
    bytes: u64,
    _memory: ScratchGrant<'account>,
}

impl<'source, 'account> IntegerIdentity<'source, 'account> {
    pub(super) fn new(
        context: &SourceContext<'account>,
        sequence: &'source dyn WireSequence,
    ) -> Result<ControlFlow<(), Self>, IntegerIdentityError> {
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let memory = context.reserve(1, std::mem::size_of::<Self>() as u64)?;
        let ControlFlow::Continue(bytes) = walk_bytes(context, sequence, &mut |_, _| Ok(()))?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(Self {
            sequence,
            context: *context,
            bytes,
            _memory: memory,
        }))
    }
}

impl IdentityInteger for IntegerIdentity<'_, '_> {
    type Error = IntegerIdentityError;
    type Stop = ();

    fn signed_bytes_len(&self) -> Result<ControlFlow<(), u64>, Self::Error> {
        Ok(projection_checkpoint()?.map_continue(|()| self.bytes))
    }

    fn append_signed_bytes(self, digest: &mut Sha256) -> Result<ControlFlow<()>, Self::Error> {
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _memory = self.context.reserve(
            1,
            (std::mem::size_of::<Result<ControlFlow<(), u64>, IntegerIdentityError>>()
                + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
        )?;
        let ControlFlow::Continue(actual) =
            walk_bytes(&self.context, self.sequence, &mut |observed, byte| {
                if observed > self.bytes {
                    return Err(IntegerIdentityError::LengthExceeded {
                        declared: self.bytes,
                        observed,
                    });
                }
                digest.update([byte]);
                Ok(())
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if actual != self.bytes {
            return Err(IntegerIdentityError::LengthMismatch {
                declared: self.bytes,
                actual,
            });
        }
        Ok(ControlFlow::Continue(()))
    }
}

fn walk_bytes(
    context: &SourceContext<'_>,
    sequence: &dyn WireSequence,
    consume: &mut impl FnMut(u64, u8) -> Result<(), IntegerIdentityError>,
) -> Result<ControlFlow<(), u64>, IntegerIdentityError> {
    let _memory = context.reserve(
        1,
        (std::mem::size_of::<u64>()
            + std::mem::size_of::<Result<Projection, ProjectionVisitError<IntegerIdentityError>>>()
            + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    )?;
    let mut bytes = 0_u64;
    let projected = try_visit_elements(sequence, &mut |node| {
        let WireNode::Unsigned(value) = node else {
            return Err(IntegerIdentityError::NonUnsignedByte);
        };
        let byte = u8::try_from(value)
            .map_err(|source| IntegerIdentityError::ByteRange { value, source })?;
        bytes = bytes
            .checked_add(1)
            .ok_or(IntegerIdentityError::LengthOverflow { previous: bytes })?;
        consume(bytes, byte)?;
        Ok(ControlFlow::Continue(()))
    })
    .map_err(|failure| match failure {
        ProjectionVisitError::Visitor { source } => source,
        ProjectionVisitError::Projection { source } => IntegerIdentityError::Projection(source),
    })?;
    if projected == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(bytes))
}

#[cfg(test)]
mod tests;
