use super::{NativeEncodingWorkError, ReportEncodingWork, wire};
use crate::errors::NativeResponseMeasurementError;
use crate::mapping::response::ResponseEncoding;
use connectrpc::{ConnectError, ErrorCode};
use precision_operations::{NativeProducerError, OperationError};
use precision_pass_host::PassBudget;

impl ReportEncodingWork {
    pub(super) const WORKSPACE_BYTES: usize = size_of::<Self>()
        + size_of::<buffa::SizeCache>()
        + size_of::<Result<Self, NativeEncodingWorkError>>()
        + size_of::<Vec<u32>>()
        + size_of::<Result<(), std::collections::TryReserveError>>()
        + Self::FAILURE_STORAGE_BYTES;

    /// Measures an existing report after original cumulative traversal and allocation admission.
    pub(in crate::mapping::derived::native) fn length(
        report: &wire::AnalyzeStaticResponse,
        encoding: ResponseEncoding,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError> {
        Self::with_report_measurement(report, encoding, budget, |bytes, _| bytes)
    }

    /// Exact report length and its admitted generated-message and scalar work.
    pub(in crate::mapping::derived::native) fn length_with_work(
        report: &wire::AnalyzeStaticResponse,
        encoding: ResponseEncoding,
        budget: &mut PassBudget<'_>,
    ) -> Result<(u64, Self), OperationError> {
        Self::with_report_measurement(report, encoding, budget, |bytes, work| (bytes, work))
    }

    fn with_report_measurement<R>(
        report: &wire::AnalyzeStaticResponse,
        encoding: ResponseEncoding,
        budget: &mut PassBudget<'_>,
        visitor: impl FnOnce(u64, Self) -> R,
    ) -> Result<R, OperationError> {
        Self::admit_workspace(encoding, budget)?;
        let work = Self::of(report, || budget.charge_entries(1)).map_err(Self::failure)?;
        let bytes = work.measure(encoding, budget, |cache| {
            encoding.length_with_cache(report, cache)
        })?;
        Ok(visitor(bytes, work))
    }

    /// Measures a constructed native view with its original accumulated work and budget.
    ///
    /// # Errors
    /// Original traversal, allocation, codec or deadline failure.
    pub(in crate::mapping::derived::native) fn view_length<'view, V>(
        self,
        message: &V,
        encoding: ResponseEncoding,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError>
    where
        V: buffa::ViewEncode<'view> + serde::Serialize,
    {
        Self::admit_workspace(encoding, budget)?;
        self.measure(encoding, budget, |cache| {
            encoding.view_length(message, cache)
        })
    }

    /// Measures a constructed owned envelope with its original accumulated work and budget.
    ///
    /// # Errors
    /// Original traversal, allocation, codec or deadline failure.
    pub(in crate::mapping::derived::native) fn owned_length<M>(
        self,
        message: &M,
        encoding: ResponseEncoding,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError>
    where
        M: buffa::Message + serde::Serialize,
    {
        Self::admit_workspace(encoding, budget)?;
        self.measure(encoding, budget, |cache| {
            encoding.length_with_cache(message, cache)
        })
    }

    pub(in crate::mapping::derived::native) fn envelope_length<M>(
        self,
        message: &M,
        arrays: &[(&str, usize, u64)],
        measure: &crate::mapping::response::ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError>
    where
        M: buffa::Message + serde::Serialize,
    {
        Self::admit_workspace(measure.encoding, budget)?;
        self.measure(measure.encoding, budget, |cache| {
            measure.length_with_cache(message, arrays, cache)
        })
    }

    fn admit_workspace(
        encoding: ResponseEncoding,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        budget
            .charge_payload(Self::WORKSPACE_BYTES + encoding.state_bytes())
            .map_err(|cause| NativeProducerError::from(cause).into())
    }

    fn measure(
        self,
        encoding: ResponseEncoding,
        budget: &mut PassBudget<'_>,
        measured: impl FnOnce(&mut buffa::SizeCache) -> Result<u64, ConnectError>,
    ) -> Result<u64, OperationError> {
        let payload_bytes = if encoding.is_json() {
            self.json_scalar_bytes
        } else {
            self.message_slots
                .checked_mul(size_of::<u32>())
                .ok_or_else(|| {
                    Self::failure(NativeEncodingWorkError::CacheBytes {
                        slots: self.message_slots,
                    })
                })?
        };
        budget
            .charge_payload(payload_bytes)
            .map_err(NativeProducerError::from)?;
        let mut spill = Vec::<u32>::new();
        if !encoding.is_json() {
            spill
                .try_reserve_exact(self.message_slots)
                .map_err(|source| {
                    Self::failure(NativeEncodingWorkError::CacheAllocation {
                        slots: self.message_slots,
                        source,
                    })
                })?;
        }
        let mut cache = buffa::SizeCache::with_spill_buffer(spill);
        let length = measured(&mut cache)
            .map_err(|source| NativeProducerError::ResponseMeasurement(Box::new(source)))?;
        budget.checkpoint().map_err(NativeProducerError::from)?;
        Ok(length)
    }

    pub(in crate::mapping::derived::native) fn failure(
        error: NativeEncodingWorkError,
    ) -> OperationError {
        match error {
            NativeEncodingWorkError::Stopped(stop) => NativeProducerError::from(stop).into(),
            source => NativeProducerError::from(NativeResponseMeasurementError::new(
                ErrorCode::ResourceExhausted,
                "native report encoding cannot be admitted",
                source,
            ))
            .into(),
        }
    }
}
