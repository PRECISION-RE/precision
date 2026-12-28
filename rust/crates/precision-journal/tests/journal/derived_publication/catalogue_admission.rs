//! A limit below what the catalogue holds never refuses the open, a read or a required write; it only refuses an
//! optional write that grows the catalogue past what the limit allows or what the catalogue already held.

use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_claims::{NamespaceId, NativeQualificationRefusal, SourceClass};
use precision_journal::{
    AppendRequest, CatalogFigure, CatalogUsage, DerivedError, JournalError, PendingCause,
    PublicationOutcome,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use super::support::{
    call_then_memory_code, call_then_memory_code_with_operand, diagnostics, publish_native,
    publish_unselected,
};
use crate::common::native_publication::{NativeFixture, native_fixture};
use crate::common::{Project, assert_edit, name_claim, person, status_evidence};

/// A project that published `count` distinct namespaces.
fn published(count: u8) -> Project {
    let project = Project::new();
    for operand in 0..count {
        let code = if operand == 0 {
            call_then_memory_code()
        } else {
            call_then_memory_code_with_operand(0x30 + operand)
        };
        publish_unselected(&project.journal, &code);
    }
    project
}

fn bytes_limit(limit: u64) -> ResourceBounds {
    ResourceBounds::builder()
        .derived_cache_size_bytes(limit)
        .build()
}

fn refused_by(refused: &JournalError, bound: ResourceBound) -> bool {
    match refused {
        JournalError::Derived(DerivedError::Bound(ResourceBoundError::LimitReached {
            bound: actual,
            ..
        })) => *actual == bound,
        JournalError::Derived(DerivedError::CatalogOverLimit(refusal)) => match bound {
            ResourceBound::DerivedCacheCount => refusal.figure == CatalogFigure::Namespaces,
            ResourceBound::DerivedCacheSize => refusal.figure != CatalogFigure::Namespaces,
            _ => false,
        },
        _ => false,
    }
}

/// Publishes `fixture` as the next view of its namespace.
fn publish(project: &Project, fixture: NativeFixture) -> Result<PublicationOutcome, JournalError> {
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())?;
    let std::ops::ControlFlow::Continue(snapshot) = project.journal.arbitration_snapshot()? else {
        panic!("snapshot stopped");
    };
    publish_native(project, &capability, &snapshot, fixture)
}

fn append_a_claim(project: &Project) {
    project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(vec![assert_edit(&name_claim(
                    1,
                    "canonical",
                    SourceClass::DebugInformation,
                ))])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append must complete");
}

fn usage(project: &Project) -> CatalogUsage {
    project
        .journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage must complete")
}

#[test]
fn a_byte_limit_below_the_catalogue_refuses_neither_the_open_nor_a_read_nor_a_canonical_append() {
    let project = published(2);
    let held = usage(&project);
    let lowered = project.reopened_with_bounds(bytes_limit(1));

    let measured = usage(&lowered);
    let summary = lowered
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete");
    lowered
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let evidence = status_evidence(&lowered.journal);
    append_a_claim(&lowered);

    assert_eq!(
        measured, held,
        "the figures are those of the stored catalogue"
    );
    assert_eq!(measured.namespaces, 2);
    assert!(measured.actual_bytes() > 1, "{measured:?}");
    assert_eq!(summary.namespace_count, 2);
    assert_eq!(evidence.namespaces.len(), 2);
}

#[test]
fn a_count_limit_below_the_catalogue_refuses_neither_the_open_nor_a_read_nor_a_canonical_append() {
    let project = published(2);
    let lowered =
        project.reopened_with_bounds(ResourceBounds::builder().derived_cache_count(0).build());

    lowered
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(status_evidence(&lowered.journal).namespaces.len(), 2);
    append_a_claim(&lowered);
}

#[test]
fn a_new_namespace_is_refused_past_the_count_the_catalogue_held_and_the_limit_allows() {
    let project = published(1);
    let lowered =
        project.reopened_with_bounds(ResourceBounds::builder().derived_cache_count(0).build());
    let before = usage(&lowered);

    let refused = publish(
        &lowered,
        native_fixture(&call_then_memory_code_with_operand(0x77)),
    )
    .unwrap_err();

    assert!(
        refused_by(&refused, ResourceBound::DerivedCacheCount),
        "{refused:?}"
    );
    assert_eq!(
        usage(&lowered),
        before,
        "the declined publication left nothing"
    );
}

#[test]
fn the_figures_say_what_a_byte_limit_is_measured_in() {
    let project = published(2);

    let measured = usage(&project);

    assert_eq!(
        measured.actual_bytes(),
        measured.namespace_bytes + measured.attestation_bytes + measured.control_bytes
    );
    assert_eq!(
        measured.output_bytes(),
        measured.actual_bytes() - measured.lifecycle_bytes
    );
    assert_eq!(
        measured.reserved_bytes(),
        measured.output_bytes() + measured.reserved_lifecycle_bytes
    );
    assert!(measured.attestation_bytes > 0, "{measured:?}");
    assert!(
        measured.reserved_lifecycle_bytes >= measured.lifecycle_bytes,
        "the reserve covers the lifecycle bytes held: {measured:?}"
    );
}

/// The existing namespaces named by a cycle that holds them all.
fn cycle_of_all(project: &Project) -> PendingCause {
    let namespaces: BTreeSet<NamespaceId> = status_evidence(&project.journal)
        .namespaces
        .keys()
        .copied()
        .collect();
    PendingCause::Cycle {
        namespaces: namespaces.into_iter().collect(),
    }
}

fn pend(project: &Project, code: &[u8], cause: PendingCause) {
    let fixture = native_fixture(code);
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    project
        .journal
        .producer_pending(&capability, snapshot.revision(), cause)
        .unwrap()
        .continue_value()
        .expect("pending publication must complete");
}

#[test]
fn a_required_state_change_commits_under_a_byte_limit_and_moves_only_the_lifecycle_bytes() {
    let project = published(2);
    let lowered = project.reopened_with_bounds(bytes_limit(1));
    let before = usage(&lowered);

    pend(&lowered, &call_then_memory_code(), cycle_of_all(&lowered));

    let after = usage(&lowered);
    assert_ne!(
        after.lifecycle_bytes, before.lifecycle_bytes,
        "{before:?} {after:?}"
    );
    assert_eq!(
        after.output_bytes(),
        before.output_bytes(),
        "only the lifecycle bytes moved: {before:?} {after:?}"
    );
}

#[test]
fn alternating_a_long_and_a_short_cause_mints_no_room_for_new_output() {
    let project = published(2);
    let lowered = project.reopened_with_bounds(bytes_limit(1));
    let code = call_then_memory_code();
    let first = usage(&lowered);

    for _ in 0..3 {
        pend(&lowered, &code, cycle_of_all(&lowered));
        pend(&lowered, &code, PendingCause::ReconstructionRequired);
    }

    let last = usage(&lowered);
    assert_eq!(
        last.output_bytes(),
        first.output_bytes(),
        "{first:?} {last:?}"
    );
    let refused = publish(
        &lowered,
        native_fixture(&call_then_memory_code_with_operand(0x77)),
    )
    .unwrap_err();
    assert!(
        refused_by(&refused, ResourceBound::DerivedCacheSize),
        "{refused:?}"
    );
}

#[test]
fn a_pending_state_for_an_absent_namespace_is_optional_growth_that_a_count_limit_refuses() {
    let project = published(1);
    let lowered =
        project.reopened_with_bounds(ResourceBounds::builder().derived_cache_count(0).build());
    let fixture = native_fixture(&call_then_memory_code_with_operand(0x66));
    let capability = lowered
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = lowered
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");

    let refused = lowered
        .journal
        .producer_pending(&capability, snapshot.revision(), PendingCause::Invoking)
        .unwrap_err();

    assert!(
        refused_by(&refused, ResourceBound::DerivedCacheCount),
        "{refused:?}"
    );
    assert_eq!(usage(&lowered).namespaces, 1);
}

/// Publishes the call-then-memory namespace with `refusals` unproven-root refusals, which grow or shrink its rows and
/// leave its identity as it is.
fn publish_with_refusals(
    project: &Project,
    refusals: u64,
) -> Result<PublicationOutcome, JournalError> {
    let mut fixture = native_fixture(&call_then_memory_code());
    for index in 0..refusals {
        fixture
            .qualification
            .refusals
            .push(NativeQualificationRefusal::UnprovenRoot {
                address: VirtualAddress::new(
                    precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x20 + index,
                ),
            });
    }
    publish(project, fixture)
}

#[test]
fn under_a_byte_limit_a_namespace_may_shrink_and_never_regrow_past_what_it_held() {
    // A confirmed production and its larger observed alternative are both retained.
    let project = published(1);
    let confirmed = usage(&project).header_rows();
    publish_with_refusals(&project, 6).unwrap();
    let grown = usage(&project);
    assert_eq!(grown.header_rows(), confirmed + 1);
    let lowered = project.reopened_with_bounds(bytes_limit(1));

    publish_with_refusals(&lowered, 1).unwrap();
    let shrunk = usage(&lowered);
    let regrown = publish_with_refusals(&lowered, 6).unwrap_err();
    let equal = publish_with_refusals(&lowered, 1);

    assert!(
        shrunk.output_bytes() < grown.output_bytes(),
        "{grown:?} {shrunk:?}"
    );
    assert_eq!(shrunk.header_rows(), grown.header_rows());
    assert!(
        refused_by(&regrown, ResourceBound::DerivedCacheSize),
        "{regrown:?}"
    );
    assert!(
        equal.is_ok(),
        "an equal-size replacement is admitted: {equal:?}"
    );
    assert_eq!(usage(&lowered).output_bytes(), shrunk.output_bytes());
}

#[test]
fn raising_the_limit_restores_the_room_for_growth_that_fits() {
    let project = published(0);
    publish_with_refusals(&project, 1).unwrap();
    let held = usage(&project);
    let lowered = project.reopened_with_bounds(bytes_limit(1));
    let refused = publish_with_refusals(&lowered, 6).unwrap_err();
    assert!(
        refused_by(&refused, ResourceBound::DerivedCacheSize),
        "growth is refused under the lowered limit: {refused:?}"
    );

    let raised = lowered.reopened_with_bounds(bytes_limit(held.reserved_bytes() * 4));
    publish_with_refusals(&raised, 6).unwrap();

    assert!(usage(&raised).output_bytes() > held.output_bytes());
}

#[test]
fn a_catalogue_larger_than_the_pass_memory_opens_and_serves_its_reads() {
    let project = published(2);
    let held = usage(&project);
    let memory = 8 * 1024;
    assert!(
        held.actual_bytes() > memory,
        "the catalogue must exceed the pass memory, or the bound is vacuous: {held:?}"
    );

    let narrow =
        project.reopened_with_bounds(ResourceBounds::builder().pass_memory_bytes(memory).build());

    assert_eq!(usage(&narrow), held);
    assert_eq!(status_evidence(&narrow.journal).namespaces.len(), 2);
    append_a_claim(&narrow);
}

#[test]
fn the_report_cache_is_a_separate_pool_whose_eviction_never_touches_the_catalogue() {
    use precision_claims::{Producer, ProducerName, ProducerVersion};
    use precision_journal::CacheConfiguration;

    let project = published(1);
    let held = usage(&project);
    let narrow = project.reopened_with_bounds(bytes_limit(1024));
    let key = |configuration: &[u8]| {
        narrow
            .journal
            .cache_key(
                crate::common::input(),
                &Producer::builder()
                    .name(ProducerName::new("derived-analysis").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
                CacheConfiguration::of(configuration),
                precision_binary_model::InputIdentity::of_content(b"witness"),
            )
            .unwrap()
            .continue_value()
            .expect("cache key projection must complete")
    };

    // Two of these reports do not fit the pool together, so each one evicts the one before it.
    for configuration in [b"a".as_slice(), b"b", b"c"] {
        let stored = narrow
            .journal
            .cache_result(&key(configuration), &[7; 300])
            .unwrap();
        assert!(
            matches!(
                stored,
                std::ops::ControlFlow::Continue(precision_journal::CacheWriteOutcome::Stored)
            ),
            "{stored:?}"
        );
    }
    assert_eq!(
        narrow.journal.cached_result(&key(b"a")).unwrap(),
        std::ops::ControlFlow::Continue(None),
        "the oldest report was evicted from the pool"
    );
    assert!(
        narrow
            .journal
            .cached_result(&key(b"c"))
            .unwrap()
            .continue_value()
            .expect("cache read must complete")
            .is_some(),
        "the newest report is held"
    );
    let oversize = narrow
        .journal
        .cache_result(&key(b"d"), &[7; 4096])
        .unwrap_err();
    assert!(
        matches!(
            oversize,
            JournalError::Cache(precision_journal::CacheError::Bound(_))
        ),
        "a report larger than the pool is refused: {oversize:?}"
    );

    assert_eq!(
        usage(&narrow),
        held,
        "report rows are counted by their own pool and never as catalogue bytes"
    );
    assert_eq!(status_evidence(&narrow.journal).namespaces.len(), 1);
}

#[test]
fn below_the_scratch_a_header_needs_the_open_reports_the_namespace_as_the_resource_it_lacks() {
    let directory = super::support::closed(published(1));
    let limit = super::support::header_peak(&directory) - 1;
    let reopened = crate::common::open_journal(
        <precision_store_redb::RedbStore as precision_store::Store>::open(&Project::store_path(
            &directory,
        ))
        .unwrap(),
        directory.path(),
        ResourceBounds::builder().pass_memory_bytes(limit).build(),
    )
    .expect("a minimum of one namespace is its own outcome, never a refusal of the open")
    .continue_value()
    .expect("journal open must complete");

    let header = reopened
        .unverified_namespaces()
        .into_iter()
        .find(|outcome| {
            outcome.operation == precision_journal::UnverifiedOperation::HeaderValidation
        })
        .expect("the header of the namespace could not be validated");
    assert_eq!(header.limit, limit, "the outcome names the limit in force");
    assert!(
        matches!(header.figure, precision_journal::UnverifiedFigure::LowerBound(bytes) if bytes > limit),
        "the operation minimum is named as a lower bound above the limit: {header:?}"
    );
}

#[test]
fn sealing_a_family_keeps_its_attestations_in_the_figures() {
    let project = published(1);
    let before = project
        .journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage must complete");
    assert!(before.attestation_bytes > 0, "the namespace is attested");

    project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[precision_journal::FamilyGeneration::FIRST],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");

    let after = project
        .journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage must complete");
    assert_eq!(
        after.attestation_bytes, before.attestation_bytes,
        "a sealed family keeps its attestation rows on disk, so they stay counted"
    );
    assert!(
        after.actual_bytes() >= before.actual_bytes(),
        "sealing moves bytes between figures and removes none: {before:?} then {after:?}"
    );
}

#[test]
fn an_advance_that_seals_nothing_still_counts_the_rows_it_writes() {
    let project = published(1);
    let limit = project
        .journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage must complete")
        .reserved_bytes();
    let tight = project.reopened_with_bounds(bytes_limit(limit));
    let mut previous = tight
        .journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage must complete")
        .actual_bytes();
    let mut refused = None;

    for _ in 0..64 {
        match tight.journal.advance_family_generation(
            tight
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[],
        ) {
            Ok(std::ops::ControlFlow::Continue(_)) => {
                let now = tight
                    .journal
                    .catalog_usage()
                    .unwrap()
                    .continue_value()
                    .expect("catalogue usage must complete")
                    .actual_bytes();
                assert!(
                    now > previous,
                    "a descriptor and a root were written and must be counted: {previous} then {now}"
                );
                previous = now;
            }
            Ok(std::ops::ControlFlow::Break(())) => panic!("generation advance stopped"),
            Err(failure) => {
                refused = Some(failure);
                break;
            }
        }
    }

    let refused = refused.expect("the rows an empty advance writes are bounded by the limit");
    assert!(
        refused_by(&refused, ResourceBound::DerivedCacheSize),
        "{refused:?}"
    );
}

/// Offers `cause` for the namespace of `code`, which `project` holds, and returns the answer.
fn offer(
    project: &Project,
    code: &[u8],
    cause: PendingCause,
) -> Result<PublicationOutcome, JournalError> {
    let fixture = native_fixture(code);
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let std::ops::ControlFlow::Continue(outcome) =
        project
            .journal
            .producer_pending(&capability, snapshot.revision(), cause)?
    else {
        panic!("pending publication stopped");
    };
    Ok(outcome)
}

fn refused_cause(refused: &JournalError) -> bool {
    matches!(
        refused,
        JournalError::Derived(DerivedError::PendingCauseRefused { .. })
    )
}

#[test]
fn a_cause_the_journal_would_not_record_is_refused_and_the_catalogue_is_unchanged() {
    let project = published(2);
    let code = call_then_memory_code();
    let held: Vec<NamespaceId> = status_evidence(&project.journal)
        .namespaces
        .keys()
        .copied()
        .collect();
    let stranger = native_fixture(&[0xc3]).recipe.namespace().unwrap();
    let before = usage(&project);
    let sorted_held = {
        let mut sorted = held.clone();
        sorted.sort();
        sorted
    };
    let mut reversed = sorted_held.clone();
    reversed.reverse();
    let producer_of_another_recipe = precision_claims::Producer::builder()
        .name(precision_claims::ProducerName::new("another-producer").unwrap())
        .version(precision_claims::ProducerVersion::new("9").unwrap())
        .build();

    for (cause, why) in [
        (
            PendingCause::Cycle {
                namespaces: sorted_held.iter().chain(&sorted_held).copied().collect(),
            },
            "a duplicate member",
        ),
        (
            PendingCause::Cycle {
                namespaces: reversed,
            },
            "members out of order",
        ),
        (
            PendingCause::Cycle {
                namespaces: vec![stranger],
            },
            "a namespace the catalogue does not hold",
        ),
        (
            PendingCause::Cycle {
                namespaces: Vec::new(),
            },
            "no member",
        ),
        (
            PendingCause::UnavailableProducer {
                producer: producer_of_another_recipe,
            },
            "a producer that is not the producer of the recipe",
        ),
        (
            PendingCause::RetentionBound {
                limit: precision_journal::RetentionLimit::EntryCount,
            },
            "a cause only the retention step records",
        ),
    ] {
        let refused = offer(&project, &code, cause).unwrap_err();
        assert!(refused_cause(&refused), "{why}: {refused:?}");
    }

    assert_eq!(usage(&project), before, "nothing was stored");
}

#[test]
fn the_slot_a_required_write_stores_fits_the_reserve_measured_before_it() {
    let project = published(2);
    let lowered = project.reopened_with_bounds(bytes_limit(1));
    let before = usage(&lowered);

    pend(&lowered, &call_then_memory_code(), cycle_of_all(&lowered));

    let after = usage(&lowered);
    assert!(
        after.lifecycle_bytes <= before.reserved_lifecycle_bytes,
        "the slot fits in what was reserved for it before it was stored: {before:?} then {after:?}"
    );
}

#[test]
fn an_open_over_a_limit_warns_with_the_limits_and_the_figures_and_keeps_the_catalogue() {
    drop(diagnostics());
    let project = published(2);
    let figures = usage(&project);
    let lowered = project.reopened_with_bounds(bytes_limit(1));
    let tagged = format!("reserved_bytes={}", figures.reserved_bytes());

    let log = diagnostics();
    let line = log
        .lines()
        .find(|line| {
            line.contains("holds more than its configured limits allow")
                && line.contains(&tagged)
                && line.contains("byte_limit=1 ")
        })
        .unwrap_or_else(|| panic!("the open warns: {log}"));

    assert!(
        line.contains("byte_limit=1") && line.contains("ReservedBytes"),
        "the line names the limit and the figure that exceeds it: {line}"
    );
    assert_eq!(usage(&lowered), figures, "the catalogue is kept whole");
}

#[test]
fn an_open_within_its_limits_does_not_warn() {
    // A byte limit no other test uses tags the lines of this one in the process-wide log.
    const TAG: u64 = 7_654_321;
    drop(diagnostics());
    let project = published(1);
    let within = project.reopened_with_bounds(bytes_limit(TAG));
    let _over = within.reopened_with_bounds(
        ResourceBounds::builder()
            .derived_cache_size_bytes(TAG)
            .derived_cache_count(0)
            .build(),
    );

    let log = diagnostics();

    let warned = |count: &str| {
        log.lines().any(|line| {
            line.contains("holds more than its configured limits allow")
                && line.contains(&format!("byte_limit={TAG} namespace_limit={count}"))
        })
    };
    assert!(
        warned("0"),
        "the capture sees the open that is over its count limit: {log}"
    );
    assert!(
        !warned("65536"),
        "the open within both limits did not warn: {log}"
    );
}

#[test]
fn limits_of_zero_keep_the_catalogue_whole_and_refuse_only_new_output() {
    let project = published(2);
    let before = project
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete");
    let held = usage(&project);
    let zero = project.reopened_with_bounds(
        ResourceBounds::builder()
            .derived_cache_size_bytes(0)
            .derived_cache_count(0)
            .build(),
    );

    let summary = zero
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete");
    append_a_claim(&zero);
    let refused = publish(&zero, native_fixture(&[0x90, 0x90, 0xc3])).unwrap_err();

    assert_eq!(summary.revision.incarnation, before.revision.incarnation);
    assert_eq!(summary.namespace_count, before.namespace_count);
    assert_eq!(summary.selected, before.selected);
    assert_eq!(usage(&zero).namespaces, held.namespaces);
    assert!(
        refused_by(&refused, ResourceBound::DerivedCacheCount),
        "{refused:?}"
    );
    assert_eq!(
        usage(&zero).namespaces,
        held.namespaces,
        "nothing was stored"
    );
}

#[test]
fn every_required_cause_change_moves_the_lifecycle_bytes_and_never_the_output() {
    let project = published(2);
    let lowered = project.reopened_with_bounds(bytes_limit(1));
    let code = call_then_memory_code();
    let output = usage(&lowered).output_bytes();

    for cause in [
        PendingCause::Invoking,
        PendingCause::ChangedReads,
        PendingCause::MissingOutput,
        PendingCause::ReconstructionRequired,
        cycle_of_all(&lowered),
        PendingCause::Invoking,
    ] {
        pend(&lowered, &code, cause);
        assert_eq!(
            usage(&lowered).output_bytes(),
            output,
            "a required cause change adds no output byte"
        );
    }
}

#[test]
fn the_headers_of_a_sealed_family_stay_in_the_figures_and_count_against_the_count_limit() {
    let project = published(1);
    assert_eq!(usage(&project).header_rows(), 1);
    project
        .journal
        .advance_family_generation(
            project
                .journal
                .analysis_summary()
                .unwrap()
                .continue_value()
                .expect("summary must complete")
                .revision,
            &[precision_journal::FamilyGeneration::FIRST],
        )
        .unwrap()
        .continue_value()
        .expect("generation advance must complete");
    let sealed = usage(&project);
    assert_eq!(
        (
            sealed.namespaces,
            sealed.historical_headers,
            sealed.invalid_headers
        ),
        (0, 1, 0),
        "no routed header, one in the sealed family, none invalid: {sealed:?}"
    );

    let limited =
        project.reopened_with_bounds(ResourceBounds::builder().derived_cache_count(1).build());
    let refused = publish(&limited, native_fixture(&[0x90, 0xc3])).unwrap_err();

    assert!(
        refused_by(&refused, ResourceBound::DerivedCacheCount),
        "the sealed header still counts, so a second header is declined: {refused:?}"
    );
}

#[test]
fn the_header_of_a_fenced_namespace_is_counted_as_invalid() {
    use precision_store::{Store as _, StoreRead as _, StoreWriter as _, TableName};
    let project = published(1);
    let Project { directory, journal } = project;
    drop(journal);
    let path = Project::store_path(&directory);
    let store = precision_store_redb::RedbStore::open(&path).unwrap();
    {
        let headers = TableName::new("derived-namespaces-g1").unwrap();
        let production = store
            .read()
            .unwrap()
            .scan_from(headers, &[], usize::MAX)
            .unwrap()
            .into_iter()
            .find(|row| row.key().len() == 64)
            .expect("the published namespace has an original production key");
        let mut key = production.key().to_vec();
        key.push(1);
        key.extend_from_slice(&[0xab; 32]);
        let mut writer = store.write().unwrap();
        writer
            .put(TableName::new("derived-items-g1").unwrap(), &key, b"{}")
            .unwrap();
        writer.commit().unwrap();
    }
    drop(store);
    let journal = crate::common::open_journal(
        precision_store_redb::RedbStore::open(&path).unwrap(),
        directory.path(),
        ResourceBounds::default(),
    )
    .unwrap()
    .continue_value()
    .expect("journal open must complete");
    assert_eq!(
        journal.family_isolations().len(),
        1,
        "the namespace was fenced"
    );

    let measured = journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage must complete");

    assert_eq!(
        (
            measured.namespaces,
            measured.invalid_headers,
            measured.historical_headers
        ),
        (0, 1, 0),
        "{measured:?}"
    );
}

#[test]
fn a_namespace_that_shrinks_again_lowers_the_ceiling_it_may_regrow_to() {
    let project = published(1);
    let confirmed = usage(&project).header_rows();
    publish_with_refusals(&project, 6).unwrap();
    assert_eq!(usage(&project).header_rows(), confirmed + 1);
    let lowered = project.reopened_with_bounds(bytes_limit(1));
    publish_with_refusals(&lowered, 3).unwrap();
    let first = usage(&lowered).output_bytes();
    publish_with_refusals(&lowered, 1).unwrap();
    let second = usage(&lowered).output_bytes();

    let regrown = publish_with_refusals(&lowered, 3);

    assert!(second < first, "the second shrink lowers the output");
    assert!(
        refused_by(&regrown.unwrap_err(), ResourceBound::DerivedCacheSize),
        "the ceiling follows the last shrink, not the figure the store held at its first open"
    );
}

#[test]
fn under_a_count_limit_below_the_catalogue_a_namespace_may_be_replaced_and_no_header_added() {
    let project = published(2);
    let confirmed = usage(&project).header_rows();
    publish_with_refusals(&project, 3).unwrap();
    let lowered =
        project.reopened_with_bounds(ResourceBounds::builder().derived_cache_count(1).build());
    let before = usage(&lowered);
    assert_eq!(before.header_rows(), confirmed + 1);

    publish_with_refusals(&lowered, 2).expect("a replacement adds no header");
    let added = publish(
        &lowered,
        native_fixture(&call_then_memory_code_with_operand(0x77)),
    )
    .unwrap_err();

    let after = usage(&lowered);
    assert_eq!(after.namespaces, before.namespaces);
    assert_eq!(after.header_rows(), before.header_rows());
    assert!(
        refused_by(&added, ResourceBound::DerivedCacheCount),
        "{added:?}"
    );
}

#[test]
fn a_canonical_append_that_excludes_a_selected_namespace_moves_the_lifecycle_bytes_alone() {
    use precision_claims::{
        Claim, ClaimContent, EvidenceClass, FactValue, ReadSelector, ReturnBehavior,
    };
    let project = Project::new();
    let fixture = native_fixture(&call_then_memory_code());
    let namespace = fixture.recipe.namespace().unwrap();
    project
        .journal
        .append(&super::support::select_request(&fixture.recipe))
        .unwrap()
        .continue_value()
        .expect("selection must complete");
    let ReadSelector::Fact { fact } = fixture.qualification.return_queries()[0].selector().clone()
    else {
        panic!("the fixture target has a mapped return slot");
    };
    let producer = fixture.recipe.request.producer.clone();
    publish(&project, fixture).unwrap();
    let lowered = project.reopened_with_bounds(bytes_limit(1));
    let before = usage(&lowered);
    let claim = Claim::new(
        ClaimContent::builder()
            .bounds(lowered.journal.bounds())
            .element(fact.element())
            .value(FactValue::NoReturn {
                behavior: ReturnBehavior::DoesNotReturn,
            })
            .source(SourceClass::HumanDecision)
            .producer(producer)
            .attribution(person())
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap(),
    );

    lowered
        .journal
        .append(&crate::common::assert_request(&[claim]))
        .expect("a canonical append is never refused by the byte limit")
        .continue_value()
        .expect("append must complete");

    let after = usage(&lowered);
    assert!(
        matches!(
            lowered
                .journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot must complete")
                .namespace_state(namespace),
            Some(precision_journal::NamespaceState::Pending {
                cause: PendingCause::ChangedReads
            })
        ),
        "the canonical decision excluded the namespace that read the fact"
    );
    assert_eq!(
        after.output_bytes(),
        before.output_bytes(),
        "{before:?} then {after:?}"
    );
    assert_ne!(after.lifecycle_bytes, before.lifecycle_bytes);
}

#[test]
fn a_byte_limit_of_zero_alone_keeps_the_selection_and_its_attribution_and_refuses_an_empty_namespace()
 {
    let project = Project::new();
    let fixture = native_fixture(&call_then_memory_code());
    project
        .journal
        .append(&super::support::select_request(&fixture.recipe))
        .unwrap()
        .continue_value()
        .expect("selection must complete");
    publish(&project, fixture).unwrap();
    let before = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let selection = before.manifest().selected_analysis().to_vec();
    let incarnation = before.revision().incarnation;
    assert_eq!(selection.len(), 1, "one analysis is selected");
    let zero = project.reopened_with_bounds(
        ResourceBounds::builder()
            .derived_cache_size_bytes(0)
            .build(),
    );

    append_a_claim(&zero);
    let empty = publish(&zero, native_fixture(&[0xc3])).unwrap_err();

    let after = zero
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(after.revision().incarnation, incarnation);
    assert_eq!(
        after.manifest().selected_analysis(),
        selection.as_slice(),
        "the selected recipes and who selected them are preserved"
    );
    assert!(
        refused_by(&empty, ResourceBound::DerivedCacheSize),
        "a namespace with no item row still adds a header: {empty:?}"
    );
}

/// The recipe of `code` as another release of the producer writes it: the same namespace, another producer version in
/// its cache identity, which the semantic recipe leaves out.
fn another_release_of(
    code: &[u8],
) -> (precision_journal::DerivedRecipe, precision_claims::Producer) {
    let mut recipe = native_fixture(code).recipe;
    let release = precision_claims::Producer::builder()
        .name(recipe.identity.producer().name().clone())
        .version(precision_claims::ProducerVersion::new("9.9.9").unwrap())
        .build();
    recipe.identity = precision_journal::CacheIdentity::builder()
        .input(*recipe.identity.input())
        .producer(release.clone())
        .configuration(recipe.identity.configuration())
        .build();
    (recipe, release)
}

#[test]
fn an_unavailable_producer_is_judged_against_the_producer_of_the_stored_header_not_the_capability()
{
    let project = published(1);
    let code = call_then_memory_code();
    let stored = native_fixture(&code).recipe.identity.producer().clone();
    let (recipe, release) = another_release_of(&code);
    assert_eq!(
        recipe.namespace().unwrap(),
        native_fixture(&code).recipe.namespace().unwrap(),
        "the release shares the namespace"
    );
    let capability = project.journal.register_native_producer(recipe).unwrap();
    let revision = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();

    let refused = project
        .journal
        .producer_pending(
            &capability,
            revision,
            PendingCause::UnavailableProducer { producer: release },
        )
        .unwrap_err();
    let admitted = project.journal.producer_pending(
        &capability,
        revision,
        PendingCause::UnavailableProducer { producer: stored },
    );

    assert!(
        matches!(
            refused,
            JournalError::Derived(DerivedError::PendingCauseRefused { .. })
        ),
        "the capability's producer is not the header's: {refused:?}"
    );
    assert!(
        matches!(
            &admitted,
            Ok(std::ops::ControlFlow::Continue(
                PublicationOutcome::Stored { .. }
            ))
        ),
        "the stored producer is admitted: {admitted:?}"
    );
}

#[test]
fn damage_of_one_header_beside_a_lowered_count_limit_fences_it_without_refusing_the_open() {
    use precision_store::{Store as _, StoreRead as _, StoreWriter as _, TableName};
    let project = published(3);
    assert_eq!(
        project
            .journal
            .catalog_usage()
            .unwrap()
            .continue_value()
            .expect("catalogue usage must complete")
            .header_rows(),
        3,
        "three physical header rows before the damage"
    );
    let Project { directory, journal } = project;
    drop(journal);
    let path = Project::store_path(&directory);
    {
        let store = precision_store_redb::RedbStore::open(&path).unwrap();
        let headers = TableName::new("derived-namespaces-g1").unwrap();
        let header = store
            .read()
            .unwrap()
            .scan_from(headers, &[], usize::MAX)
            .unwrap()
            .remove(0);
        let mut writer = store.write().unwrap();
        writer
            .put(headers, header.key(), b"a header that does not decode")
            .unwrap();
        writer.commit().unwrap();
    }

    let reopened = crate::common::open_journal(
        precision_store_redb::RedbStore::open(&path).unwrap(),
        directory.path(),
        ResourceBounds::builder().derived_cache_count(1).build(),
    )
    .expect("the damage of one namespace never refuses the project, a count limit below the catalogue neither")
    .continue_value().expect("journal open must complete");

    let isolations = reopened.family_isolations();
    assert_eq!(isolations.len(), 1);
    assert_eq!(
        isolations[0].fenced.len(),
        1,
        "that namespace alone is fenced"
    );
    let figures = reopened
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage must complete");
    assert_eq!(
        (
            figures.namespaces,
            figures.invalid_headers,
            figures.header_rows()
        ),
        (2, 1, 3),
        "two active headers, the fenced one invalid, three physical rows: {figures:?}"
    );
    drop(reopened);
    let losses = {
        let store = precision_store_redb::RedbStore::open(&path).unwrap();
        store
            .read()
            .unwrap()
            .scan_from(
                precision_journal::constants::STATE_TABLE,
                b"baseline-unavailable/",
                usize::MAX,
            )
            .unwrap()
            .into_iter()
            .filter(|row| row.key().starts_with(b"baseline-unavailable/"))
            .count()
    };
    assert_eq!(losses, 1, "the fenced namespace has its loss record");
}

#[test]
fn an_enumeration_failure_during_a_transition_is_its_typed_cause_and_changes_nothing() {
    use super::counting_store::CountingStore;
    use precision_store::Store as _;
    let project = published(2);
    let Project { directory, journal } = project;
    drop(journal);
    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let failing = store.failing_table.clone();
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("journal open must complete");
    let before = journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage must complete");
    let token = journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete")
        .revision;
    *failing.lock().unwrap() = Some("derived-items-g1".to_owned());

    let refused = journal.advance_family_generation(token, &[]);

    assert!(
        matches!(
            refused,
            Err(JournalError::Store(precision_store::StoreError::Busy))
        ),
        "the failed enumeration is the store error that stopped it, never zero usage and never damage: {:?}",
        refused.map(|_| ())
    );
    *failing.lock().unwrap() = None;
    assert_eq!(
        journal
            .catalog_usage()
            .unwrap()
            .continue_value()
            .expect("catalogue usage must complete"),
        before,
        "the refused transition left the figures as they were"
    );
}
