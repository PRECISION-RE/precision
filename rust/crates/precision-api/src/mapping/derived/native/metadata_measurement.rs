use connectrpc::ConnectError;
use precision_contract::precision::analysis::v1 as wire;
use precision_contract::precision::pagination::v1::PageRefusal;
use precision_pass_host::PassBudget;

use super::metadata_encoding::{measure_work, refusal_work, summary_work};
use crate::mapping::pagination::PageMeasurement;
use crate::mapping::response::{ResponseEncoding, ResponseMeasure};

/// Original-account codec measurements of a namespace metadata page.
#[derive(Debug)]
pub(super) struct MetadataMeasurement(pub(super) ResponseEncoding);

impl PageMeasurement<wire::NativeNamespaceSummary, wire::ListNativeNamespacesResponse>
    for MetadataMeasurement
{
    fn reserve_response(&mut self, budget: &mut PassBudget<'_>) -> Result<(), ConnectError> {
        budget
            .charge_storage::<wire::ListNativeNamespacesResponse>(0)
            .map_err(crate::mapping::pagination::resource_failure)?;
        budget
            .charge_storage::<precision_contract::precision::annotation::v1::AnalysisRevision>(0)
            .map_err(crate::mapping::pagination::resource_failure)?;
        budget
            .charge_storage::<String>(precision_binary_model::SHA256_HEX_CHARS)
            .map_err(crate::mapping::pagination::resource_failure)?;
        budget
            .charge_storage::<String>(precision_binary_model::SHA256_HEX_CHARS)
            .map_err(crate::mapping::pagination::resource_failure)?;
        Ok(())
    }
    fn response(
        &mut self,
        response: &wire::ListNativeNamespacesResponse,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError> {
        measure_work(response, budget)
            .and_then(|work| work.owned_length(response, self.0, budget))
            .map_err(crate::ErrorCodes::of)
    }

    fn json_response(
        &mut self,
        response: &wire::ListNativeNamespacesResponse,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError> {
        measure_work(response, budget)
            .and_then(|work| work.owned_length(response, ResponseEncoding::json(), budget))
            .map_err(crate::ErrorCodes::of)
    }

    fn item(
        &mut self,
        item: &wire::NativeNamespaceSummary,
        singleton: &wire::ListNativeNamespacesResponse,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError> {
        if self.0.is_json() {
            summary_work(item, budget)
                .and_then(|work| work.owned_length(item, self.0, budget))
                .map_err(crate::ErrorCodes::of)
        } else {
            let bytes = self.response(singleton, budget)?;
            ResponseMeasure::repeated_contribution(bytes, measure.empty_length())
        }
    }

    fn refusal(
        &mut self,
        refusal: &PageRefusal,
        singleton: &wire::ListNativeNamespacesResponse,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError> {
        if self.0.is_json() {
            refusal_work(refusal, budget)
                .and_then(|work| work.owned_length(refusal, self.0, budget))
                .map_err(crate::ErrorCodes::of)
        } else {
            let bytes = self.response(singleton, budget)?;
            ResponseMeasure::repeated_contribution(bytes, measure.empty_length())
        }
    }

    fn envelope(
        &mut self,
        empty: &wire::ListNativeNamespacesResponse,
        arrays: &[(&str, usize, u64)],
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError> {
        measure_work(empty, budget)
            .and_then(|work| work.envelope_length(empty, arrays, measure, budget))
            .map_err(crate::ErrorCodes::of)
    }
}
