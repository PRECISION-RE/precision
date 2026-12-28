use std::sync::{Arc, OnceLock};
use std::time::Instant;

use precision_clock::{Clock, SteppingClock};
use precision_project::{OpenAuthority, OpenOptions, OpenOutcome, Project};
use precision_reproducibility::ArtifactIdentity;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store_redb::RedbStore;
use precision_version_control::CommitIdentity;
use precision_version_control_gix::GixVersionControl;

use crate::query::report_key::ReportKey;
use crate::query::{QueryError, ReportLookup, ReportParameters, TimedActivity};
use crate::{AnalysisParts, OperationError, Operations, OperationsConfig};

/// Time reported by a query refused while waiting for the current reader.
const TIME_BUDGET_MS: u64 = 2000;

/// Clock readings available to enter the wait and check the occupied slot.
const LOOKUP_TICKS: u32 = 32;

/// The clock stays fixed through setup and the uncontended read. It advances for the waiting reader.
#[derive(Debug)]
struct LookupClock {
    opening: Instant,
    steps: SteppingClock,
    started: OnceLock<()>,
}

impl Clock for LookupClock {
    fn now(&self) -> Instant {
        if self.started.get().is_some() {
            self.steps.now()
        } else {
            self.opening
        }
    }
}

#[test]
fn a_query_that_waits_past_its_time_budget_is_refused_for_the_wait() {
    let directory = precision_fixtures::ProjectDirectory::new();
    let bounds = ResourceBounds::builder()
        .pass_time_budget_ms(TIME_BUDGET_MS)
        .build();
    let steps = SteppingClock::new(bounds.pass_time_budget() / LOOKUP_TICKS);
    let clock = Arc::new(LookupClock {
        opening: steps.now(),
        steps,
        started: OnceLock::new(),
    });
    let options = OpenOptions::builder()
        .clock(Arc::clone(&clock) as Arc<dyn Clock>)
        .create(true)
        .identity(CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap())
        .build();
    let authority = OpenAuthority::new(&options)
        .unwrap()
        .continue_value()
        .expect("the opening authority must be admitted");
    let std::ops::ControlFlow::Continue(OpenOutcome::Opened { project, .. }) =
        Project::<RedbStore, GixVersionControl>::open(
            directory.root(),
            GixVersionControl::open(directory.root()).unwrap(),
            options,
            &authority.memory(),
            &|| authority.checkpoint(),
        )
        .unwrap()
    else {
        panic!("the project must open");
    };
    let artifact = ArtifactIdentity::new("report-wait-fixture").unwrap();
    let std::ops::ControlFlow::Continue(operations) = Operations::builder()
        .project(*project)
        .parts(
            AnalysisParts::builder()
                .loader(Arc::new(
                    precision_loader_object::ObjectLoader::attested(artifact.clone()).unwrap(),
                ))
                .primary_decoder(Arc::new(
                    precision_decoder_iced_x86::IcedDecoder::attested(artifact.clone()).unwrap(),
                ))
                .secondary_decoder(Arc::new(precision_decoder_yaxpeax_x86::YaxpeaxDecoder))
                .native_analysis_artifact(artifact)
                .build(),
        )
        .config(OperationsConfig::builder().bounds(bounds).build())
        .context(authority.context())
        .build()
        .unwrap()
    else {
        panic!("the operations construction stopped");
    };
    let (path, input) = directory.write_small_image("waiting.exe");
    let actor = precision_fixtures::human("report-wait", "alice");
    assert!(operations.load_input(&path, &actor).unwrap().is_continue());
    let parameters = ReportParameters::builder()
        .input(input)
        .additional_entries(&[])
        .minimum_string_characters(4)
        .build();
    assert!(matches!(
        operations.stored_report(parameters).unwrap(),
        std::ops::ControlFlow::Continue(ReportLookup::Missing)
    ));
    let slot = operations.report_slots().slot(&ReportKey::from(parameters));
    let _turn = slot.read_turn(|| Ok::<(), ()>(())).unwrap();

    clock.started.set(()).unwrap();
    let refused = operations.stored_report(parameters);

    assert!(
        matches!(
            &refused,
            Err(OperationError::Query(QueryError::TimeBudget {
                activity: TimedActivity::ReadWait,
                bound: ResourceBound::PassTimeBudget,
                limit: TIME_BUDGET_MS,
            }))
        ),
        "{refused:?}"
    );
}
