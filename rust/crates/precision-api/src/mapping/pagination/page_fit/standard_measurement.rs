use super::super::page_response::PageResponse;
use super::PageMeasurement;
use crate::mapping::response::{ResponseEncoding, ResponseMeasure};
use connectrpc::ConnectError;
use precision_contract::precision::pagination::v1::PageRefusal;
use precision_pass_host::PassBudget;
use serde::Serialize;

#[derive(Debug)]
pub(super) struct StandardMeasurement(pub(super) ResponseEncoding);

impl<W: Serialize, R: PageResponse<Item = W>> PageMeasurement<W, R> for StandardMeasurement {
    fn reserve_response(&mut self, budget: &mut PassBudget<'_>) -> Result<(), ConnectError> {
        budget
            .charge_storage::<R>(0)
            .map_err(super::super::page_admission::resource_failure)
    }
    fn response(
        &mut self,
        response: &R,
        _budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError> {
        self.0.length(response)
    }
    fn json_response(
        &mut self,
        response: &R,
        _budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError> {
        ResponseEncoding::json_length(response)
    }
    fn item(
        &mut self,
        item: &W,
        singleton: &R,
        measure: &ResponseMeasure,
        _budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError> {
        measure.contribution(item, singleton)
    }
    fn refusal(
        &mut self,
        item: &PageRefusal,
        singleton: &R,
        measure: &ResponseMeasure,
        _budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError> {
        measure.contribution(item, singleton)
    }
    fn envelope(
        &mut self,
        empty: &R,
        arrays: &[(&str, usize, u64)],
        measure: &ResponseMeasure,
        _budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError> {
        measure.length(empty, arrays)
    }
}
