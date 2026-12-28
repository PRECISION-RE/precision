//! Exact response fitting with one measurement per item and bounded cursor-envelope work per candidate.
use connectrpc::{ConnectError, ErrorCode};
use precision_contract::precision::pagination::v1::PageRefusal;
use precision_resource_bounds::{LiveMemoryReservation, ResourceAdmission, ResourceBound};
use serde::Serialize;

use super::PageToken;
use super::page_admission::resource_failure;
use super::page_response::PageResponse;
use crate::mapping::response::{ResponseEncoding, ResponseMeasure};
use precision_pass_host::{PassBudget, PassStop};

mod page_measurement;
mod standard_measurement;
#[cfg(test)]
mod tests;
pub(crate) use page_measurement::PageMeasurement;
use standard_measurement::StandardMeasurement;

/// Response format and bounds shared by every outcome of one listing page.
#[derive(Clone, Copy)]
pub(crate) struct PageFitter {
    pub(crate) limit: usize,
    pub(crate) cap: u64,
    pub(crate) encoding: ResponseEncoding,
    pub(crate) item_field: &'static str,
}

/// Response rows and cursor identities accumulated while one admitted source row is live.
pub(crate) struct ProjectedPage<W> {
    items: Vec<W>,
    identities: Vec<String>,
    items_capacity: Option<LiveMemoryReservation>,
    identities_capacity: Option<LiveMemoryReservation>,
}

impl<W> Default for ProjectedPage<W> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            identities: Vec::new(),
            items_capacity: None,
            identities_capacity: None,
        }
    }
}

impl<W> ProjectedPage<W> {
    pub(crate) fn push(
        &mut self,
        limit: usize,
        identity: impl std::fmt::Display,
        project: impl FnOnce(&mut PassBudget<'_>) -> Result<W, ConnectError>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), ConnectError> {
        if self.items.len() >= limit {
            return Err(invalid_response());
        }
        reserve_projected_item(&mut self.items, &mut self.items_capacity, limit, budget)?;
        reserve_projected_item(
            &mut self.identities,
            &mut self.identities_capacity,
            limit,
            budget,
        )?;
        let item = project(budget)?;
        let identity = admitted_identity(identity, budget)?;
        self.items.push(item);
        self.identities.push(identity);
        Ok(())
    }

    pub(crate) fn fit<B, R>(
        mut self,
        fitter: PageFitter,
        binding: &B,
        response: impl Fn(Vec<W>, Vec<PageRefusal>, String) -> R,
        budget: &mut PassBudget<'_>,
    ) -> Result<R, ConnectError>
    where
        W: Serialize,
        B: Serialize,
        R: PageResponse<Item = W>,
    {
        // The wire rows can move into the completed response. The identities
        // remain temporary and release their live capacity at the end of fitting.
        budget
            .context()
            .adopt_live_memory(&mut self.items_capacity)
            .map_err(PassStop::from)
            .map_err(resource_failure)?;
        fitter.fit_projected_with_budget(self.items, self.identities, binding, response, budget)
    }
}

fn reserve_projected_item<T>(
    values: &mut Vec<T>,
    capacity: &mut Option<LiveMemoryReservation>,
    limit: usize,
    budget: &mut PassBudget<'_>,
) -> Result<(), ConnectError> {
    let length = values.len();
    if length == values.capacity() {
        let additional = length.max(1).min(limit - length);
        let layout = std::alloc::Layout::array::<T>(length + additional).map_err(|source| {
            ConnectError::internal("native projected page capacity overflows").with_source(source)
        })?;
        let mut replacement = None;
        budget
            .context()
            .admit_live_memory(0, layout.size() as u64, &mut replacement)
            .map_err(PassStop::from)
            .map_err(resource_failure)?;
        values.try_reserve_exact(additional).map_err(|source| {
            ConnectError::internal("native projected page allocation refused").with_source(source)
        })?;
        *capacity = replacement;
    }
    Ok(())
}

impl PageFitter {
    /// Fits complete encoded responses; returned and refused items advance the same cursor.
    pub(crate) fn fit_with_budget<T, W, B, R, I: std::fmt::Display>(
        self,
        items: &[T],
        binding: &B,
        to_wire: impl Fn(&T, &mut PassBudget<'_>) -> Result<W, ConnectError>,
        identity: impl Fn(&T) -> I,
        response: impl Fn(Vec<W>, Vec<PageRefusal>, String) -> R,
        budget: &mut PassBudget<'_>,
    ) -> Result<R, ConnectError>
    where
        W: Serialize,
        R: PageResponse<Item = W>,
        B: Serialize,
    {
        let total = items.len();
        Self::admit_projection::<W>(total, budget)?;
        let mut identities = Vec::with_capacity(total);
        let mut projected = Vec::with_capacity(total);
        for item in items {
            let wire = to_wire(item, budget)?;
            let identity = admitted_identity(identity(item), budget)?;
            identities.push(identity);
            projected.push(wire);
        }
        self.fit_projected_with_budget(projected, identities, binding, response, budget)
    }

    /// Admits the projected page and its cursor identities before construction.
    pub(crate) fn admit_projection<W>(
        total: usize,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), ConnectError> {
        budget
            .charge_storage::<Vec<W>>(total.saturating_mul(size_of::<W>()))
            .map_err(resource_failure)?;
        budget
            .charge_storage::<Vec<String>>(total.saturating_mul(size_of::<String>()))
            .map_err(resource_failure)?;
        Ok(())
    }

    /// Fits already admitted items and their matching cursor identities.
    pub(crate) fn fit_projected_with_budget<W, B, R>(
        self,
        projected: Vec<W>,
        identities: Vec<String>,
        binding: &B,
        response: impl Fn(Vec<W>, Vec<PageRefusal>, String) -> R,
        budget: &mut PassBudget<'_>,
    ) -> Result<R, ConnectError>
    where
        W: Serialize,
        R: PageResponse<Item = W>,
        B: Serialize,
    {
        self.fit_projected_with_measurement(
            projected,
            identities,
            binding,
            response,
            budget,
            &mut StandardMeasurement(self.encoding),
        )
    }

    /// Fits projected items with the caller's admitted codec traversal.
    pub(crate) fn fit_projected_with_measurement<W, B, R>(
        self,
        projected: Vec<W>,
        identities: Vec<String>,
        binding: &B,
        response: impl Fn(Vec<W>, Vec<PageRefusal>, String) -> R,
        budget: &mut PassBudget<'_>,
        measurement: &mut impl PageMeasurement<W, R>,
    ) -> Result<R, ConnectError>
    where
        W: Serialize,
        R: PageResponse<Item = W>,
        B: Serialize,
    {
        let total = projected.len();
        if total != identities.len() {
            return Err(invalid_response());
        }
        let complete_token = continuation(
            binding,
            identities.last().map(String::as_str),
            total == self.limit,
            budget,
        )?;
        measurement.reserve_response(budget)?;
        let complete = response(projected, Vec::new(), complete_token);
        if measurement.response(&complete, budget)? <= self.cap {
            return Ok(complete);
        }
        self.fit_prefix(
            complete.into_parts().0,
            identities,
            binding,
            response,
            budget,
            measurement,
        )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one fitting pass, its admissions preceding the items they pay for"
    )]
    fn fit_prefix<W, B, R>(
        self,
        items: Vec<W>,
        identities: Vec<String>,
        binding: &B,
        response: impl Fn(Vec<W>, Vec<PageRefusal>, String) -> R,
        budget: &mut PassBudget<'_>,
        measurement: &mut impl PageMeasurement<W, R>,
    ) -> Result<R, ConnectError>
    where
        W: Serialize,
        R: PageResponse<Item = W>,
        B: Serialize,
    {
        let total = items.len();
        budget
            .charge_storage::<Vec<W>>(total.saturating_mul(size_of::<W>()))
            .map_err(resource_failure)?;
        budget
            .charge_storage::<Vec<PageRefusal>>(total.saturating_mul(size_of::<PageRefusal>()))
            .map_err(resource_failure)?;
        budget.charge_storage::<W>(0).map_err(resource_failure)?;
        budget
            .charge_payload(ResponseMeasure::construction_bytes())
            .map_err(resource_failure)?;
        measurement.reserve_response(budget)?;
        let empty = response(Vec::new(), Vec::new(), String::new());
        let measure = ResponseMeasure::from_empty_length(
            self.encoding,
            measurement.response(&empty, budget)?,
        )?;
        let mut kept = Vec::new();
        kept.try_reserve_exact(total).map_err(|source| {
            ConnectError::internal("listing item allocation refused").with_source(source)
        })?;
        let mut refusals = Vec::new();
        refusals.try_reserve_exact(total).map_err(|source| {
            ConnectError::internal("listing refusal allocation refused").with_source(source)
        })?;
        let mut kept_bytes = 0_u64;
        let mut refusal_bytes = 0_u64;
        let mut token = String::new();
        budget
            .charge_storage::<String>(token.len())
            .map_err(resource_failure)?;
        measurement.reserve_response(budget)?;
        let mut measured = measurement.envelope(
            &response(Vec::new(), Vec::new(), token.clone()),
            &[],
            &measure,
            budget,
        )?;
        for (index, (wire, item_id)) in items.into_iter().zip(identities).enumerate() {
            budget.checkpoint().map_err(resource_failure)?;
            let more = index + 1 < total || total == self.limit;
            let next_token = continuation(binding, Some(&item_id), more, budget)?;
            let (wire, contribution) =
                measured_item(wire, &response, &measure, budget, measurement)?;
            budget
                .charge_storage::<String>(next_token.len())
                .map_err(resource_failure)?;
            measurement.reserve_response(budget)?;
            let envelope = response(Vec::new(), Vec::new(), next_token.clone());
            let envelope_bytes = measurement.json_response(&envelope, budget)?;
            budget
                .check_payload(usize::try_from(envelope_bytes).unwrap_or(usize::MAX))
                .map_err(resource_failure)?;
            let attempted = measurement.envelope(
                &envelope,
                &[(self.item_field, 1, contribution)],
                &measure,
                budget,
            )?;
            let (candidate, next_kept, next_refusals) = if attempted > self.cap {
                let (refusal, bytes) = self.measured_refusal(
                    item_id,
                    attempted,
                    &response,
                    &measure,
                    budget,
                    measurement,
                )?;
                let candidate = measurement.envelope(
                    &envelope,
                    &[
                        (self.item_field, kept.len(), kept_bytes),
                        (
                            "refusals",
                            refusals.len() + 1,
                            refusal_bytes.saturating_add(bytes),
                        ),
                    ],
                    &measure,
                    budget,
                )?;
                (candidate, None, Some((refusal, bytes)))
            } else {
                let candidate = measurement.envelope(
                    &envelope,
                    &[
                        (
                            self.item_field,
                            kept.len() + 1,
                            kept_bytes.saturating_add(contribution),
                        ),
                        ("refusals", refusals.len(), refusal_bytes),
                    ],
                    &measure,
                    budget,
                )?;
                (candidate, Some((wire, contribution)), None)
            };
            if candidate > self.cap {
                if kept.is_empty() && refusals.is_empty() {
                    return Err(ConnectError::new(
                        ErrorCode::ResourceExhausted,
                        "api-response-size cannot hold one listing outcome and its cursor",
                    ));
                }
                break;
            }
            if let Some((item, bytes)) = next_kept {
                kept.push(item);
                kept_bytes = kept_bytes.saturating_add(bytes);
            }
            if let Some((refusal, bytes)) = next_refusals {
                refusals.push(refusal);
                refusal_bytes = refusal_bytes.saturating_add(bytes);
            }
            token = next_token;
            measured = candidate;
        }
        if measured > self.cap {
            return Err(ConnectError::new(
                ErrorCode::ResourceExhausted,
                "api-response-size cannot hold the listing envelope",
            ));
        }
        measurement.reserve_response(budget)?;
        let fitted = response(kept, refusals, token);
        ResponseMeasure::verify_length(measurement.response(&fitted, budget)?, measured)?;
        Ok(fitted)
    }

    fn measured_refusal<W, R: PageResponse<Item = W>>(
        self,
        item_id: String,
        attempted: u64,
        response: &impl Fn(Vec<W>, Vec<PageRefusal>, String) -> R,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
        measurement: &mut impl PageMeasurement<W, R>,
    ) -> Result<(PageRefusal, u64), ConnectError> {
        budget
            .charge_storage::<PageRefusal>(ResourceBound::ApiResponseSize.name().len())
            .map_err(resource_failure)?;
        let refusal = PageRefusal {
            item_id,
            bound: ResourceBound::ApiResponseSize.name().to_owned(),
            limit: self.cap,
            attempted,
            ..Default::default()
        };
        budget
            .charge_storage::<Vec<PageRefusal>>(size_of::<PageRefusal>())
            .map_err(resource_failure)?;
        let mut singleton_refusals = Vec::new();
        singleton_refusals.try_reserve_exact(1).map_err(|source| {
            ConnectError::internal("listing refusal allocation refused").with_source(source)
        })?;
        singleton_refusals.push(refusal);
        measurement.reserve_response(budget)?;
        let singleton = response(Vec::new(), singleton_refusals, String::new());
        let bytes = measurement.refusal(
            singleton.refusals().first().ok_or_else(invalid_response)?,
            &singleton,
            measure,
            budget,
        )?;
        let refusal = singleton
            .into_parts()
            .1
            .into_iter()
            .next()
            .ok_or_else(invalid_response)?;
        Ok((refusal, bytes))
    }

    #[cfg(test)]
    fn fit<T: Serialize, W: Serialize, B: Serialize, R: PageResponse<Item = W>>(
        self,
        items: &[T],
        binding: &B,
        convert: impl Fn(&T) -> W,
        identity: impl Fn(&T) -> String,
        response: impl Fn(Vec<W>, Vec<PageRefusal>, String) -> R,
    ) -> Result<R, ConnectError> {
        let context = precision_fixtures::checked_pass_context(
            &precision_resource_bounds::ResourceBounds::default(),
            PassBudget::resource_declarations(),
        );
        let mut budget = PassBudget::new(&context);
        self.fit_with_budget(
            items,
            binding,
            |item, budget| super::page_admission::project(item, budget, &convert),
            identity,
            response,
            &mut budget,
        )
    }
}

fn measured_item<W: Serialize, R: PageResponse<Item = W>>(
    wire: W,
    response: &impl Fn(Vec<W>, Vec<PageRefusal>, String) -> R,
    measure: &ResponseMeasure,
    budget: &mut PassBudget<'_>,
    measurement: &mut impl PageMeasurement<W, R>,
) -> Result<(W, u64), ConnectError> {
    budget
        .charge_storage::<Vec<W>>(size_of::<W>())
        .map_err(resource_failure)?;
    let mut singleton_items = Vec::new();
    singleton_items.try_reserve_exact(1).map_err(|source| {
        ConnectError::internal("listing item allocation refused").with_source(source)
    })?;
    singleton_items.push(wire);
    measurement.reserve_response(budget)?;
    let singleton = response(singleton_items, Vec::new(), String::new());
    let contribution = measurement.item(
        singleton.items().first().ok_or_else(invalid_response)?,
        &singleton,
        measure,
        budget,
    )?;
    let wire = singleton
        .into_parts()
        .0
        .into_iter()
        .next()
        .ok_or_else(invalid_response)?;
    Ok((wire, contribution))
}

fn continuation<B: Serialize>(
    binding: &B,
    after: Option<&str>,
    more: bool,
    budget: &mut PassBudget<'_>,
) -> Result<String, ConnectError> {
    match after {
        Some(after) if more => PageToken { binding, after }.issue_with_budget(budget),
        _ => Ok(String::new()),
    }
}

pub(crate) fn admitted_identity(
    value: impl std::fmt::Display,
    budget: &mut PassBudget<'_>,
) -> Result<String, ConnectError> {
    use std::fmt::Write as _;
    budget
        .charge_storage::<String>(0)
        .map_err(resource_failure)?;
    let mut writer = precision_pass_host::BudgetPayloadWriter::new(budget);
    let formatted = write!(writer, "{value}");
    if let Some(cause) = writer.take_failure() {
        return Err(resource_failure(cause));
    }
    formatted.map_err(|source| {
        ConnectError::internal("listing identity cannot be formatted").with_source(source)
    })?;
    Ok(value.to_string())
}

fn invalid_response() -> ConnectError {
    ConnectError::new(ErrorCode::Internal, "page response lost a measured outcome")
}
