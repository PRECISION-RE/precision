//! Checkpoint commits and reopening projects with uncheckpointed claims.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a bench that cannot build its project has nothing to time and must stop"
)]

mod support;

use criterion::{BatchSize, BenchmarkId, Criterion};
use precision_project::{CheckpointOutcome, CheckpointReason};

use support::Fixture;
use support::constants::CLAIM_COUNTS;

fn main() {
    let mut criterion = Criterion::default().configure_from_args();
    for count in CLAIM_COUNTS {
        criterion.bench_with_input(
            BenchmarkId::new("checkpoint", count),
            &count,
            |bencher, count| {
                bencher.iter_batched(
                    || Fixture::populated(*count),
                    |(fixture, project)| {
                        let recorded = match project.checkpoint(CheckpointReason::ExplicitSave) {
                            Ok(CheckpointOutcome::Recorded(recorded)) => recorded,
                            Ok(outcome) => {
                                panic!("the populated checkpoint benchmark produced {outcome:?}")
                            }
                            Err(error) => panic!("checkpoint benchmark failed: {error:?}"),
                        };
                        (fixture, project, recorded)
                    },
                    BatchSize::PerIteration,
                );
            },
        );
        criterion.bench_with_input(
            BenchmarkId::new("recovery", count),
            &count,
            |bencher, count| {
                bencher.iter_batched(
                    || {
                        let (fixture, project) = Fixture::populated(*count);
                        drop(project);
                        fixture
                    },
                    |fixture| {
                        let project = fixture.open();
                        (fixture, project)
                    },
                    BatchSize::PerIteration,
                );
            },
        );
    }
    criterion.final_summary();
}
