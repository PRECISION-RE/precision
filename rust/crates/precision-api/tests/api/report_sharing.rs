//! Queries that need the same stored report at once share one decode of it.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use precision_binary_model::InputIdentity;
use precision_contract::precision::query::v1::{
    DisassembleFunctionRequest, DisassembleRangeRequest,
};
use precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS;
use precision_operations::{QueryView, ReportParameters};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt};

use crate::support::queries::{Analysed, Project, queried, runtime};
use crate::support::query_images::reference_image;

/// The message a query logs once it decoded a stored report, before it keeps it.
const DECODED: &str = "a stored report is decoded";
/// Time a second query is given to answer while the first one holds its decode.
const SECOND_QUERY_WAIT: Duration = Duration::from_secs(5);

/// The message of an event.
#[derive(Default)]
struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

/// Holds the thread that decodes a report until it is released.
struct Gate {
    reached: Sender<()>,
    release: Mutex<Receiver<()>>,
}

impl<S: Subscriber> Layer<S> for Gate {
    fn on_event(&self, event: &Event<'_>, _context: Context<'_, S>) {
        let mut message = Message::default();
        event.record(&mut message);
        if message.0 == DECODED {
            self.reached.send(()).unwrap();
            let release = self.release.lock().unwrap_or_else(PoisonError::into_inner);
            release.recv().unwrap();
        }
    }
}

/// What a query of `analysed` does to find its report.
fn lookup(analysed: &Analysed) -> impl Fn() -> QueryView + Clone + Send + 'static {
    let input: InputIdentity = analysed.input.parse().unwrap();
    let operations = Arc::clone(analysed.harness.api.operations());
    move || {
        let parameters = ReportParameters::builder()
            .input(input)
            .additional_entries(&[])
            .minimum_string_characters(precision_static_analysis::DEFAULT_MINIMUM_STRING_CHARACTERS)
            .build();
        operations
            .query_view(parameters)
            .unwrap()
            .continue_value()
            .unwrap()
    }
}

/// Starts `query` and returns once it holds the report it decoded, until the returned sender releases it.
fn holding_a_decode(
    query: impl Fn() -> QueryView + Send + 'static,
) -> (thread::JoinHandle<QueryView>, Sender<()>) {
    let (reached, decoding) = channel();
    let (release, released) = channel();
    let gate = Gate {
        reached,
        release: Mutex::new(released),
    };
    let held = thread::spawn(move || {
        let subscriber = tracing_subscriber::registry().with(gate);
        tracing::subscriber::with_default(subscriber, query)
    });
    decoding.recv().unwrap();
    (held, release)
}

/// Two queries of one project, the second one started while the first one holds the report it decoded.
async fn two_queries(bounds: ResourceBounds) -> (QueryView, QueryView) {
    let project = Project {
        bounds,
        ..Project::default()
    };
    let analysed = Analysed::with(&reference_image(), project).await;
    let query = lookup(&analysed);
    let (first, release) = holding_a_decode(query.clone());
    let (answered, answer) = channel();
    let second = thread::spawn(move || {
        let view = query();
        answered.send(()).ok();
        view
    });
    // A second query that decodes on its own answers here, before the first one is released.
    answer.recv_timeout(SECOND_QUERY_WAIT).ok();
    release.send(()).unwrap();
    (first.join().unwrap(), second.join().unwrap())
}

#[tokio::test]
async fn a_second_query_waits_for_the_decode_and_shares_it() {
    let (first, second) = two_queries(ResourceBounds::default()).await;

    assert!(Arc::ptr_eq(first.report(), second.report()));
}

#[tokio::test]
async fn a_second_query_shares_the_decode_of_a_report_that_is_not_kept() {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::QueryReports, 0);

    let (first, second) = two_queries(bounds).await;

    assert!(Arc::ptr_eq(first.report(), second.report()));
}

/// The two code operations look their report up as the queries do, so they wait for the same decode.
#[tokio::test]
async fn the_code_of_a_function_and_of_a_range_waits_for_the_decode_a_query_holds() {
    let analysed = Analysed::new(&reference_image()).await;
    let (first, release) = holding_a_decode(lookup(&analysed));
    let queries = analysed.queries();
    let at_the_entry = || queried(&runtime(SMALL_IMAGE_TEXT_ADDRESS));
    let mut function = Box::pin(queries.disassemble_function(DisassembleFunctionRequest {
        input: analysed.input.clone(),
        address: at_the_entry().into(),
        ..Default::default()
    }));
    let mut range = Box::pin(queries.disassemble_range(DisassembleRangeRequest {
        input: analysed.input.clone(),
        first: at_the_entry().into(),
        last: at_the_entry().into(),
        ..Default::default()
    }));

    // An operation that decodes on its own answers within the wait, before the decode is released.
    let early = tokio::time::timeout(SECOND_QUERY_WAIT, &mut function).await;
    assert!(early.is_err(), "the function code did not wait");
    let early = tokio::time::timeout(SECOND_QUERY_WAIT, &mut range).await;
    assert!(early.is_err(), "the range code did not wait");
    release.send(()).unwrap();
    first.join().unwrap();

    function.await.unwrap();
    range.await.unwrap();
}
