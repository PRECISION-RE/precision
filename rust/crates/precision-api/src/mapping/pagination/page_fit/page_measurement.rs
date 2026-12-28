use crate::mapping::response::ResponseMeasure;
use connectrpc::ConnectError;
use precision_contract::precision::pagination::v1::PageRefusal;
use precision_pass_host::PassBudget;

/// Admitted codec traversal for one fitted page.
pub(crate) trait PageMeasurement<W, R> {
    fn reserve_response(&mut self, budget: &mut PassBudget<'_>) -> Result<(), ConnectError>;
    fn response(&mut self, response: &R, budget: &mut PassBudget<'_>) -> Result<u64, ConnectError>;
    fn json_response(
        &mut self,
        response: &R,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError>;
    fn item(
        &mut self,
        item: &W,
        singleton: &R,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError>;
    fn refusal(
        &mut self,
        item: &PageRefusal,
        singleton: &R,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError>;
    fn envelope(
        &mut self,
        empty: &R,
        arrays: &[(&str, usize, u64)],
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, ConnectError>;
}
