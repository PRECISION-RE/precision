//! The time budget of a pass covers the search of a query.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use connectrpc::{ConnectError, ErrorCode};
use precision_clock::Clock;
use precision_contract::precision::query::v1::{
    ReferencesRequest, SearchStringsRequest, search_strings_request::TextFilter,
};
use precision_resource_bounds::{ResourceBound, ResourceBounds};

use crate::support::queries::{Analysed, Project, queried, runtime};
use crate::support::query_images::{
    PUSHED, many_pushes_image, many_strings_image, reference_image,
};

/// Rows the searched images hold, above the checks the budget admits.
const ROWS: usize = 3000;
/// Checks a deadline admits once the clock moves at each of them.
const BUDGET_CHECKS: u64 = 2000;
/// Budgets spent while the report is looked up, each at another step of the lookup.
const LOOKUP_BUDGETS: [u64; 5] = [1, 2, 3, 5, 8];

/// A clock that stands still until it is started, then moves one millisecond at each read.
#[derive(Debug)]
struct StartedClock {
    base: Instant,
    elapsed: Mutex<Duration>,
    started: AtomicBool,
}

impl StartedClock {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            base: Instant::now(),
            elapsed: Mutex::new(Duration::ZERO),
            started: AtomicBool::new(false),
        })
    }

    fn start(&self) {
        self.started.store(true, Ordering::SeqCst);
    }
}

impl Clock for StartedClock {
    fn now(&self) -> Instant {
        let mut elapsed = self.elapsed.lock().unwrap_or_else(PoisonError::into_inner);
        if self.started.load(Ordering::SeqCst) {
            *elapsed += Duration::from_millis(1);
        }
        self.base + *elapsed
    }
}

async fn analysed(image: &[u8], clock: Arc<StartedClock>) -> Analysed {
    analysed_within(image, clock, BUDGET_CHECKS).await
}

async fn analysed_within(image: &[u8], clock: Arc<StartedClock>, checks: u64) -> Analysed {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassTimeBudget, checks);
    let project = Project {
        bounds,
        clock,
        ..Project::default()
    };
    Analysed::with(image, project).await
}

fn assert_budget_refusal(refusal: &ConnectError) {
    assert_eq!(refusal.code, ErrorCode::DeadlineExceeded, "{refusal:?}");
    let message = refusal.message.clone().unwrap_or_default();
    assert!(message.contains("pass-time-budget"), "{message}");
}

#[tokio::test]
async fn a_string_search_beyond_the_time_budget_is_refused_by_its_bound() {
    let clock = StartedClock::new();
    let analysed = analysed(&many_strings_image(ROWS), Arc::clone(&clock)).await;
    let request = SearchStringsRequest {
        input: analysed.input.clone(),
        text_filter: Some(TextFilter::Pattern("z".to_owned())),
        page_size: 1,
        ..Default::default()
    };
    let queries = analysed.queries();
    queries.search_strings(request.clone()).await.unwrap();

    clock.start();
    let refusal = queries.search_strings(request).await.err().unwrap();

    assert_budget_refusal(&refusal);
}

#[tokio::test]
async fn a_reference_search_beyond_the_time_budget_is_refused_by_its_bound() {
    let clock = StartedClock::new();
    let analysed = analysed(&many_pushes_image(ROWS), Arc::clone(&clock)).await;
    let request = ReferencesRequest {
        input: analysed.input.clone(),
        address: queried(&runtime(PUSHED)).into(),
        page_size: 1,
        ..Default::default()
    };
    let queries = analysed.queries();
    queries.references_to(request.clone()).await.unwrap();

    clock.start();
    let refusal = queries.references_to(request).await.err().unwrap();

    assert_budget_refusal(&refusal);
}

#[tokio::test]
async fn a_time_budget_spent_before_the_search_is_refused_by_its_bound() {
    for checks in LOOKUP_BUDGETS {
        let clock = StartedClock::new();
        let analysed = analysed_within(&reference_image(), Arc::clone(&clock), checks).await;
        let request = ReferencesRequest {
            input: analysed.input.clone(),
            address: queried(&runtime(PUSHED)).into(),
            ..Default::default()
        };

        clock.start();
        let refusal = analysed
            .queries()
            .references_to(request)
            .await
            .err()
            .unwrap();

        assert_budget_refusal(&refusal);
    }
}
