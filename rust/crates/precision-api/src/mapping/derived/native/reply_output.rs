use super::error::NativeReplyOutputError;
use crate::errors::NativeResponseMeasurementError;
use bytes::{Bytes, BytesMut};
use connectrpc::ErrorCode;
use precision_operations::{NativeProducerError, OperationError};
use precision_pass_host::{COLLECTION_OVERHEAD_BYTES, PassBudget};

/// Initialized output backing and shared ownership prepared before native candidate effects.
#[derive(Debug, Default)]
pub(super) struct NativeReplyOutput {
    buffer: BytesMut,
}

impl NativeReplyOutput {
    const FRAME_BYTES: usize = size_of::<Vec<u8>>()
        + size_of::<Bytes>()
        + size_of::<BytesMut>() * 2
        + size_of::<Result<BytesMut, Bytes>>()
        + size_of::<Result<(), std::collections::TryReserveError>>()
        + NativeResponseMeasurementError::source_storage_bytes::<NativeReplyOutputError>();

    /// Admits a replacement alongside the previous buffer without copying unfinished output.
    pub(super) fn reserve(
        &mut self,
        bytes: u64,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        if bytes <= self.buffer.len() as u64 {
            return Ok(());
        }
        budget
            .charge_payload(Self::FRAME_BYTES)
            .map_err(NativeProducerError::from)?;
        let required = usize::try_from(bytes)
            .map_err(|_| Self::failure(NativeReplyOutputError::LengthOverflow { bytes }))?;
        budget
            .charge_payload(COLLECTION_OVERHEAD_BYTES)
            .map_err(NativeProducerError::from)?;
        budget
            .charge_payload(required)
            .map_err(NativeProducerError::from)?;
        let mut backing = Vec::new();
        backing.try_reserve_exact(required).map_err(|source| {
            Self::failure(NativeReplyOutputError::Allocation {
                bytes: required,
                source,
            })
        })?;
        backing.resize(required, 0);
        let mut buffer = Bytes::from(backing)
            .try_into_mut()
            .map_err(|_| Self::failure(NativeReplyOutputError::BufferNotUnique))?;
        let shared = buffer.split_off(0);
        drop(buffer);
        self.buffer = shared;
        budget
            .checkpoint()
            .map_err(NativeProducerError::from)
            .map_err(Into::into)
    }

    /// Prepays the fixed final carrier, moved backing and emission-result state.
    pub(super) fn reserve_completion<Message>(
        encoding: crate::mapping::response::ResponseEncoding,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        let frame = size_of::<Self>()
            + size_of::<Bytes>()
            + size_of::<crate::mapping::response::EncodedResponse<Message>>()
            + size_of::<
                Result<
                    crate::mapping::response::EncodedResponse<Message>,
                    connectrpc::ConnectError,
                >,
            >()
            + size_of::<Result<usize, connectrpc::ConnectError>>()
            + size_of::<usize>()
            + encoding.emission_state_bytes();
        budget
            .charge_payload(frame)
            .map_err(NativeProducerError::from)
            .map_err(Into::into)
    }

    /// Initialized fixed output slice; writes cannot increase the backing allocation.
    pub(super) fn as_mut_slice(&mut self) -> &mut [u8] {
        self.buffer.as_mut()
    }

    /// Moves the completed shared backing without allocating transport metadata.
    pub(super) fn finish(mut self, written: usize) -> Bytes {
        self.buffer.truncate(written);
        self.buffer.freeze()
    }

    fn failure(cause: NativeReplyOutputError) -> OperationError {
        let code = match &cause {
            NativeReplyOutputError::BufferNotUnique => ErrorCode::Internal,
            NativeReplyOutputError::LengthOverflow { .. }
            | NativeReplyOutputError::Allocation { .. } => ErrorCode::ResourceExhausted,
        };
        NativeProducerError::from(NativeResponseMeasurementError::new(
            code,
            "native reply output cannot be prepared",
            cause,
        ))
        .into()
    }
}

#[cfg(test)]
mod tests;
