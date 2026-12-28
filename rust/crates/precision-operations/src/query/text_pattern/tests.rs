use std::sync::Arc;

use precision_clock::{Clock, ManualClock, SteppingClock};
use precision_pass_host::{Deadline, PassBudget, PassStop};
use precision_resource_bounds::{ResourceBound, ResourceBounds};

use super::checked_text::BYTES_PER_PIECE;
use super::{BYTES_PER_CHECK, TextPattern};
use crate::query::PatternError;
use crate::query::budget_fixture::with_budget;

/// Bytes a small expression compiles into several times over.
const TIGHT_PATTERN_SIZE: u64 = 1024;

fn matches(pattern: &str, text: &str) -> bool {
    let pattern = TextPattern::compile(pattern, &ResourceBounds::default()).unwrap();
    with_budget(|budget| pattern.matches(text, budget).unwrap())
}

#[test]
fn an_expression_matches_anywhere_in_a_name_and_folds_case_on_request() {
    assert!(matches(
        "Critical.*Section",
        "KERNEL32.dll!LeaveCriticalSection"
    ));
    assert!(!matches("Critical.*Section", "leavecriticalsection"));
    assert!(matches("(?i)criticalsection", "LeaveCriticalSection"));
}

#[test]
fn a_long_text_is_matched_as_a_short_one_is() {
    let filler = "a ".repeat(BYTES_PER_CHECK);
    let long = format!("{filler}Needle{filler}end");
    for pattern in [
        "Needle",
        "(?i)needle",
        "needle",
        "^a",
        "^Needle",
        "end$",
        "Needle$",
        r"\bend\b",
        r"(?-u:\b)end",
        "a*",
        "x",
    ] {
        let compiled = TextPattern::compile(pattern, &ResourceBounds::default()).unwrap();
        let expected = compiled.engine.is_match(&long);
        assert_eq!(matches(pattern, &long), expected, "{pattern}");
    }
}

#[test]
fn a_long_text_beyond_the_deadline_stops_the_match() {
    let pattern = TextPattern::compile("x", &ResourceBounds::default()).unwrap();
    let bounds = ResourceBounds::default();
    let clock = Arc::new(ManualClock::new());
    let deadline = Deadline::starting_with(
        Arc::clone(&clock) as Arc<dyn Clock>,
        bounds.pass_time_budget(),
    );
    let context = precision_fixtures::checked_pass_context_with_deadline(
        &bounds,
        PassBudget::resource_declarations(),
        deadline,
    );
    let budget = PassBudget::new(&context);
    clock.advance(bounds.pass_time_budget());

    let stopped = pattern.matches(&"a".repeat(BYTES_PER_CHECK * 2), &budget);

    assert!(matches!(stopped, Err(PassStop::DeadlineReached)));
}

/// A long text whose second byte sequence the automaton cannot read beside a word boundary.
fn accented(position: usize) -> String {
    let filler = "a ".repeat(BYTES_PER_CHECK);
    let (head, tail) = filler.split_at(position);
    format!("\u{e9}{head} Needle {tail}{filler}end\u{e9}")
}

#[test]
fn a_long_text_the_automaton_gives_up_is_matched_as_the_engine_reads_it() {
    for pattern in [
        r"\bNeedle\b",
        r"Needle\b",
        r"\bend",
        r"end\b",
        r"end\u{e9}\b",
        r"^\u{e9}\b",
        r"\b\u{e9}a",
        r"\bx\b",
    ] {
        let compiled = TextPattern::compile(pattern, &ResourceBounds::default()).unwrap();
        // Every position of the needle beside the end of a piece.
        for position in BYTES_PER_PIECE - 12..BYTES_PER_PIECE + 2 {
            let text = accented(position);
            let expected = compiled.engine.is_match(&text);
            assert_eq!(matches(pattern, &text), expected, "{pattern} at {position}");
        }
    }
}

#[test]
fn a_long_text_the_automaton_gives_up_is_read_under_the_deadline() {
    let pattern = TextPattern::compile(r"\bNeedless", &ResourceBounds::default()).unwrap();
    let bounds = ResourceBounds::default();
    // The deadline passes at the fifth reading after its start.
    let clock = Arc::new(SteppingClock::new(bounds.pass_time_budget() / 5));
    let deadline = Deadline::starting_with(clock as Arc<dyn Clock>, bounds.pass_time_budget());
    let context = precision_fixtures::checked_pass_context_with_deadline(
        &bounds,
        PassBudget::resource_declarations(),
        deadline,
    );

    let stopped = pattern.matches(&accented(0), &PassBudget::new(&context));

    assert!(matches!(stopped, Err(PassStop::DeadlineReached)));
}

#[test]
fn a_text_that_is_no_expression_is_refused() {
    assert!(matches!(
        TextPattern::compile("(", &ResourceBounds::default()),
        Err(PatternError::Syntax(_))
    ));
}

#[test]
fn a_compiled_size_above_its_bound_is_refused_with_the_bound() {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::QueryPatternSize, TIGHT_PATTERN_SIZE);
    assert!(matches!(
        TextPattern::compile("\\w{64}", &bounds),
        Err(PatternError::TooLarge {
            bound: ResourceBound::QueryPatternSize,
            limit: TIGHT_PATTERN_SIZE,
        })
    ));
}

#[test]
fn a_nesting_above_its_bound_is_refused_with_the_bound() {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::RecursionDepth, 1);
    assert!(matches!(
        TextPattern::compile("((a))", &bounds),
        Err(PatternError::TooDeep {
            bound: ResourceBound::RecursionDepth,
            limit: 1,
        })
    ));
}

/// The greatest heap a match of a pattern of many groups may take: the cache of the automaton and the sets of the
/// simulation, far below the table of one offset for each state and group.
const SIMULATION_PEAK_BYTES: u64 = 16 * 1024 * 1024;

/// A pattern of a thousand groups behind a word boundary, which the lazy automaton cannot decide next to `é`.
fn many_groups() -> String {
    format!(r"\b{}x", "(a)?".repeat(1000))
}

#[test]
fn the_simulation_of_a_pattern_of_many_groups_holds_memory_by_its_states_alone() {
    let pattern = TextPattern::compile(&many_groups(), &ResourceBounds::default()).unwrap();
    let text = "é ".repeat(BYTES_PER_CHECK);

    let measured = allocation_counter::measure(|| {
        assert!(!with_budget(|budget| pattern
            .matches(&text, budget)
            .unwrap()));
    });

    assert!(
        measured.bytes_max < SIMULATION_PEAK_BYTES,
        "a match held {} bytes",
        measured.bytes_max
    );
}

#[test]
fn a_simulation_the_pass_memory_cannot_hold_is_refused() {
    let pattern = TextPattern::compile(&many_groups(), &ResourceBounds::default()).unwrap();
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, 1);
    let context =
        precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());

    let refused = pattern.matches(&"é ".repeat(BYTES_PER_CHECK), &PassBudget::new(&context));

    assert!(refused.is_err());
}

#[test]
fn the_admitted_simulation_covers_active_states_and_pending_alternatives() {
    let groups = many_groups();
    for expression in ["x", r"\b(a|aba|b|baa)?", &groups, "(?:a?|b?|c?){400}z"] {
        let pattern = TextPattern::compile(expression, &ResourceBounds::default()).unwrap();
        let text = "é ".repeat(BYTES_PER_CHECK);
        let bounds = ResourceBounds::default();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let budget = PassBudget::new(&context);
        let expected = pattern.engine.is_match(&text);
        let measured = allocation_counter::measure(|| {
            assert_eq!(pattern.simulate(&text, &budget).unwrap(), expected);
        });
        assert!(
            measured.bytes_max <= u64::try_from(pattern.simulation_bytes).unwrap(),
            "measured {measured:?} for {} admitted bytes",
            pattern.simulation_bytes
        );
    }
}

#[test]
fn a_tight_budget_stops_the_simulation_before_the_sets_are_allocated() {
    let pattern = TextPattern::compile(&many_groups(), &ResourceBounds::default()).unwrap();
    let text = "é ".repeat(BYTES_PER_CHECK);
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(
        ResourceBound::PassMemory,
        u64::try_from(pattern.simulation_bytes).unwrap() - 1,
    );
    let context =
        precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
    let budget = PassBudget::new(&context);
    let measured = allocation_counter::measure(|| {
        assert!(pattern.simulate(&text, &budget).is_err());
    });
    assert_eq!(measured.bytes_max, 0, "unexpected heap use: {measured:?}");
}

#[test]
fn the_simulation_shares_memory_with_the_live_buffers_of_its_caller() {
    let bounds = ResourceBounds::default();
    let pattern = TextPattern::compile(&many_groups(), &bounds).unwrap();
    let text = "é ".repeat(BYTES_PER_CHECK);
    let context =
        precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
    let bytes = u64::try_from(pattern.simulation_bytes).unwrap();
    let room_for = |available| bounds.limit(ResourceBound::PassMemory) - available;
    let fits = || room_for(bytes);
    let short = || room_for(bytes - 1);

    assert!(
        !pattern
            .matches(&text, &PassBudget::with_overlap(&context, &fits))
            .unwrap()
    );
    assert!(
        pattern
            .matches(&text, &PassBudget::with_overlap(&context, &short))
            .is_err()
    );
}
