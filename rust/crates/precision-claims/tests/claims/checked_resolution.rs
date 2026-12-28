//! A resolution under a caller's checkpoint.

use precision_claims::{Claim, Policy, SourceClass, resolve, resolve_checked};

use crate::claim_fixtures::inputs::current_input;
use crate::common::{claim, primary};

/// Claims about two fact slots.
fn claims() -> [Claim; 3] {
    [
        claim(0x1000, primary("first"), SourceClass::DebugInformation),
        claim(0x1000, primary("second"), SourceClass::AnalysisHeuristic),
        claim(0x2000, primary("third"), SourceClass::DebugInformation),
    ]
}

/// The outcome of a resolution whose checkpoint refuses from its call `admitted + 1` on, and its calls.
fn admitting(admitted: usize) -> (bool, usize) {
    let mut calls = 0;
    let resolution = resolve_checked(
        &claims(),
        &Policy::default(),
        &[current_input()],
        &mut || {
            calls += 1;
            if calls > admitted { Err(()) } else { Ok(()) }
        },
    );
    (resolution.is_ok(), calls)
}

#[test]
fn a_resolution_the_checkpoint_admits_is_the_unchecked_one() {
    let resolution = resolve_checked(
        &claims(),
        &Policy::default(),
        &[current_input()],
        &mut || Ok::<_, ()>(()),
    );

    assert_eq!(
        resolution,
        Ok(resolve(&claims(), &Policy::default(), &[current_input()]))
    );
}

#[test]
fn a_refused_checkpoint_stops_the_resolution_at_once() {
    let (_, needed) = admitting(usize::MAX);
    assert!(needed >= claims().len());

    for admitted in 0..needed {
        assert_eq!(admitting(admitted), (false, admitted + 1));
    }
    assert_eq!(admitting(needed), (true, needed));
}
