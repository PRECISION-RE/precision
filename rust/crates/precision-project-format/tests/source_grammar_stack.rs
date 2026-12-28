//! Native stack accounting of the stored-bytes grammar: the visitor runs from the grammar loop, so the stack it reaches
//! measures the loop's own frames. The grammar keeps its nesting in an admitted heap stack, so the measurement must
//! not change with the nesting depth, on success, refusal, unwind or subvalue replay.

#![forbid(unsafe_code)]

use std::cell::Cell;
use std::convert::Infallible;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use precision_project_format::{SourceEvent, SourceMode, visit_source};
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;

/// Nesting of the shallow fixture.
const SHALLOW_DEPTH: usize = 1;

/// Nesting of the deep fixture: far above any schema depth, and checked to be admitted by the grammar.
const DEEP_DEPTH: usize = 10_000;

thread_local! {
    /// Lowest stack address a visitor call reached on this thread; `usize::MAX` before any call.
    static DEEPEST_CALL: Cell<usize> = const { Cell::new(usize::MAX) };
}

/// Address of a local of the calling frame: the stack grows towards lower addresses on the supported targets.
#[inline(never)]
fn stack_address() -> usize {
    let marker = 0_u8;
    std::ptr::addr_of!(marker) as usize
}

fn observe_call() {
    let here = stack_address();
    DEEPEST_CALL.with(|deepest| deepest.set(deepest.get().min(here)));
}

fn reset_observation() {
    DEEPEST_CALL.with(|deepest| deepest.set(usize::MAX));
}

/// Native stack consumed from `entry` to the deepest visitor call since the last reset.
fn consumed_since(entry: usize) -> usize {
    entry.saturating_sub(DEEPEST_CALL.with(Cell::get))
}

/// An array nested `depth` levels around one number, as stored bytes.
fn nested(depth: usize) -> Vec<u8> {
    let mut text = Vec::with_capacity(2 * depth + 1);
    text.extend(std::iter::repeat_n(b'[', depth));
    text.push(b'0');
    text.extend(std::iter::repeat_n(b']', depth));
    text
}

/// The outcome of one grammar visit, with the native stack it consumed and the events it delivered.
struct Visit {
    consumed: usize,
    events: usize,
    accepted: bool,
}

/// Visits `text` in `mode`, observing every event; `panic_at` makes the visitor panic at that event.
fn visit(text: &[u8], mode: SourceMode, panic_at: Option<usize>) -> Visit {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let entry = stack_address();
    reset_observation();
    let mut events = 0;
    let mut visitor = |_event: SourceEvent<'_>| -> Result<ControlFlow<()>, Infallible> {
        observe_call();
        events += 1;
        if panic_at == Some(events) {
            std::panic::resume_unwind(Box::new("the visitor unwinds"));
        }
        Ok(ControlFlow::Continue(()))
    };
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        run_grammar(text, &memory, mode, &mut visitor)
    }));
    Visit {
        consumed: consumed_since(entry),
        events,
        accepted: outcome.unwrap_or(false),
    }
}

#[test]
fn the_native_stack_of_a_visit_does_not_grow_with_the_nesting_depth() {
    let shallow = visit(&nested(SHALLOW_DEPTH), SourceMode::Document, None);
    let deep = visit(&nested(DEEP_DEPTH), SourceMode::Document, None);
    assert!(shallow.accepted, "the shallow document is accepted");
    assert!(deep.accepted, "the deep document is accepted");
    assert_eq!(
        deep.events,
        2 * DEEP_DEPTH + 1,
        "every token of the deep document is delivered"
    );
    assert_eq!(
        deep.consumed, shallow.consumed,
        "the grammar keeps its nesting in the heap, not on the native stack"
    );
}

#[test]
fn a_refused_document_at_depth_consumes_what_an_accepted_one_does() {
    let accepted = visit(&nested(DEEP_DEPTH), SourceMode::Document, None);
    let mut refused_text = nested(DEEP_DEPTH);
    refused_text.push(b']');
    let refused = visit(&refused_text, SourceMode::Document, None);
    assert!(accepted.accepted);
    assert!(!refused.accepted, "a trailing closer is refused");
    assert_eq!(
        refused.consumed, accepted.consumed,
        "the refusal path stays in the grammar loop's frames"
    );
}

#[test]
fn an_unwinding_visitor_at_depth_consumes_what_an_accepted_one_does() {
    let accepted = visit(&nested(DEEP_DEPTH), SourceMode::Document, None);
    let unwound = visit(&nested(DEEP_DEPTH), SourceMode::Document, Some(DEEP_DEPTH));
    assert!(!unwound.accepted, "the panic is caught outside the grammar");
    assert_eq!(
        unwound.consumed, accepted.consumed,
        "the unwind path stays in the grammar loop's frames"
    );
}

#[test]
fn a_subvalue_replay_at_depth_consumes_what_a_document_visit_does() {
    let text = nested(DEEP_DEPTH);
    let document = visit(&text, SourceMode::Document, None);
    let innermost = DEEP_DEPTH;
    let replay = visit(&text, SourceMode::Subvalue { offset: innermost }, None);
    assert!(replay.accepted, "the innermost scalar replays");
    assert_eq!(
        replay.consumed, document.consumed,
        "replay stays in the grammar loop's frames"
    );
}

/// The grammar call behind its own frame, so the native stack it consumes is measured rather than inlined away.
#[inline(never)]
fn run_grammar(
    text: &[u8],
    memory: &ScopedMemory<'_, ResourceBounds>,
    mode: SourceMode,
    visitor: &mut impl FnMut(SourceEvent<'_>) -> Result<ControlFlow<()>, Infallible>,
) -> bool {
    visit_source(text, memory, mode, visitor).is_ok()
}
