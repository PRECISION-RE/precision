use self::json_item_checks::JsonItemChecks;
use super::error::{NativeEncodingWorkError, NativeProjectionError};
use super::reply_storage::NativeReplyStorage;
use super::report_encoding_work::ReportEncodingWork;
use precision_contract::precision::analysis::v1 as wire;

use crate::mapping::response::ResponseEncoding;
use connectrpc::ConnectError;
use precision_operations::{NativeProducerError, OperationError};
use precision_pass_host::PassBudget;

mod json_item_checks;

/// Original-account scratch and scalar work retained for final item and response verification.
#[derive(Debug, Default)]
pub(super) struct NativeReplyEncoding {
    work: ReportEncodingWork,
    cache: buffa::SizeCache,
    cache_slots: usize,
    prepaid_scalar_bytes: usize,
    root_reserved: bool,
    json_item_limits: Vec<u64>,
}

impl NativeReplyEncoding {
    const PROTOBUF_TRAVERSALS: usize = 3;
    const FRAME_BYTES: usize = size_of::<ReportEncodingWork>() * 2
        + size_of::<usize>() * 3
        + size_of::<Vec<u32>>()
        + size_of::<Result<(), std::collections::TryReserveError>>()
        + ReportEncodingWork::FAILURE_STORAGE_BYTES;

    /// JSON checks the actual item spans in its one final write. Protobuf still measures
    /// individual items before the generated size and write passes for the complete reply.
    pub(super) fn reserve_recompute(
        &mut self,
        required: ReportEncodingWork,
        encoding: ResponseEncoding,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        if encoding.is_json() {
            if !self.root_reserved {
                budget
                    .charge_payload(JsonItemChecks::STATE_BYTES)
                    .map_err(NativeProducerError::from)?;
            }
            self.reserve_final(required, encoding, budget)
        } else {
            self.reserve_traversals(required, encoding, Self::PROTOBUF_TRAVERSALS, budget)
        }
    }

    /// Admits the final encoding traversals of an already fitted response.
    pub(super) fn reserve_final(
        &mut self,
        required: ReportEncodingWork,
        encoding: ResponseEncoding,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        const FINAL_JSON_TRAVERSALS: usize = 1;
        const FINAL_PROTOBUF_TRAVERSALS: usize = 2;
        let traversals = if encoding.is_json() {
            FINAL_JSON_TRAVERSALS
        } else {
            FINAL_PROTOBUF_TRAVERSALS
        };
        self.reserve_traversals(required, encoding, traversals, budget)
    }

    fn reserve_traversals(
        &mut self,
        required: ReportEncodingWork,
        encoding: ResponseEncoding,
        traversals: usize,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        budget
            .charge_payload(Self::FRAME_BYTES)
            .map_err(NativeProducerError::from)?;
        let required = self.work.maximum(required);
        for _ in 0..traversals {
            budget
                .charge_entries((required.message_slots - self.work.message_slots) as u64)
                .map_err(NativeProducerError::from)?;
            budget
                .charge_entries((required.scalar_values - self.work.scalar_values) as u64)
                .map_err(NativeProducerError::from)?;
            if !self.root_reserved {
                budget
                    .charge_entries(1)
                    .map_err(NativeProducerError::from)?;
            }
        }
        if encoding.is_json() {
            let scalar_bytes = required
                .json_scalar_bytes
                .checked_mul(traversals)
                .ok_or_else(|| {
                    ReportEncodingWork::failure(NativeEncodingWorkError::ScalarBytes {
                        current: required.json_scalar_bytes,
                        additional: required.json_scalar_bytes,
                    })
                })?;
            budget
                .charge_payload(scalar_bytes - self.prepaid_scalar_bytes)
                .map_err(NativeProducerError::from)?;
            self.prepaid_scalar_bytes = scalar_bytes;
        } else if required.message_slots > self.cache_slots {
            let bytes = required
                .message_slots
                .checked_mul(size_of::<u32>())
                .ok_or_else(|| {
                    ReportEncodingWork::failure(NativeEncodingWorkError::CacheBytes {
                        slots: required.message_slots,
                    })
                })?;
            budget
                .charge_payload(bytes)
                .map_err(NativeProducerError::from)?;
            let mut spill = Vec::new();
            spill
                .try_reserve_exact(required.message_slots)
                .map_err(|source| {
                    ReportEncodingWork::failure(NativeEncodingWorkError::CacheAllocation {
                        slots: required.message_slots,
                        source,
                    })
                })?;
            self.cache = buffa::SizeCache::with_spill_buffer(spill);
            self.cache_slots = required.message_slots;
        }
        self.work = required;
        self.root_reserved = true;
        budget
            .checkpoint()
            .map_err(NativeProducerError::from)
            .map_err(Into::into)
    }

    /// Admit a limit slot before publishing the candidate. Its outcome is known only at completion.
    pub(super) fn reserve_item(
        &mut self,
        count: usize,
        encoding: ResponseEncoding,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        if encoding.is_json() {
            budget
                .charge_storage::<u64>(0)
                .map_err(NativeProducerError::from)?;
            NativeReplyStorage::reserve_next(&mut self.json_item_limits, count, budget)
        } else {
            Self::reserve_verification(encoding, budget)
        }
    }

    /// Prepays the fixed codec frame of one actual final traversal.
    pub(super) fn reserve_verification(
        encoding: ResponseEncoding,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        budget
            .charge_payload(encoding.state_bytes())
            .map_err(NativeProducerError::from)
            .map_err(Into::into)
    }

    /// Bind the actual outcome to its own limit even when other items have unused space.
    pub(super) fn bind_item(
        &mut self,
        item: &wire::NativeRecomputeResult,
        encoding: ResponseEncoding,
        reserved: u64,
    ) -> Result<(), ConnectError> {
        if !encoding.is_json() {
            return self.verify(item, encoding, reserved);
        }
        let capacity = self.json_item_limits.capacity();
        if self.json_item_limits.len() == capacity {
            return Err(crate::ErrorCodes::internal(
                NativeProjectionError::CompletionCapacity {
                    reserved: capacity,
                    required: capacity + 1,
                },
            ));
        }
        self.json_item_limits.push(reserved);
        Ok(())
    }

    pub(super) fn emit_recompute(
        &mut self,
        response: &wire::RecomputeSelectedAnalysisResponse,
        encoding: ResponseEncoding,
        output: &mut [u8],
        reserved: u64,
    ) -> Result<usize, ConnectError> {
        if !encoding.is_json() {
            return self.emit(response, encoding, output, reserved);
        }
        let written = JsonItemChecks::encode(response, &self.json_item_limits, output)?;
        Self::checked_size(written, reserved)
    }

    /// Emits the final complete response with retained prepaid cache and fixed output.
    pub(super) fn emit<M: buffa::Message + serde::Serialize>(
        &mut self,
        message: &M,
        encoding: ResponseEncoding,
        output: &mut [u8],
        reserved: u64,
    ) -> Result<usize, ConnectError> {
        let actual = encoding.encode_into(message, &mut self.cache, output)?;
        Self::checked_size(actual, reserved)
    }

    fn checked_size(actual: u64, reserved: u64) -> Result<usize, ConnectError> {
        if actual > reserved {
            return Err(crate::ErrorCodes::internal(
                NativeProjectionError::ResponseExceedsReservation { reserved, actual },
            ));
        }
        usize::try_from(actual).map_err(crate::ErrorCodes::internal)
    }

    /// Verifies a previously admitted item or response using only retained prepaid codec state.
    pub(super) fn verify<M: buffa::Message + serde::Serialize>(
        &mut self,
        message: &M,
        encoding: ResponseEncoding,
        reserved: u64,
    ) -> Result<(), ConnectError> {
        let actual = encoding.length_with_cache(message, &mut self.cache)?;
        if actual > reserved {
            return Err(crate::ErrorCodes::internal(
                NativeProjectionError::ResponseExceedsReservation { reserved, actual },
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
