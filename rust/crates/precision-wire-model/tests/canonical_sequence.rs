//! Pairwise canonical order of a streamed sequence: the first violation is reported at finish.

#![forbid(unsafe_code)]

use precision_wire_model::{CanonicalSequence, CanonicalSequenceError};

fn order_of(elements: &[u32]) -> Result<(), CanonicalSequenceError> {
    let mut sequence = CanonicalSequence::new();
    for element in elements {
        sequence.admit(*element);
    }
    sequence.finish()
}

#[test]
fn strictly_increasing_elements_are_canonical() {
    assert_eq!(order_of(&[1, 2, 3]), Ok(()));
}

#[test]
fn an_empty_sequence_and_a_single_element_are_canonical() {
    assert_eq!(order_of(&[]), Ok(()));
    assert_eq!(order_of(&[7]), Ok(()));
}

#[test]
fn a_repeated_element_is_out_of_order_at_its_second_position() {
    assert_eq!(
        order_of(&[1, 1]),
        Err(CanonicalSequenceError::NotCanonical { position: 1 })
    );
}

#[test]
fn the_first_violation_is_reported_after_later_violations() {
    assert_eq!(
        order_of(&[2, 1, 0, 5]),
        Err(CanonicalSequenceError::NotCanonical { position: 1 })
    );
}

#[test]
fn a_later_in_order_element_does_not_clear_an_earlier_violation() {
    assert_eq!(
        order_of(&[3, 1, 4, 5]),
        Err(CanonicalSequenceError::NotCanonical { position: 1 })
    );
}

#[test]
fn a_domain_relation_replaces_the_strict_order() {
    let mut sequence = CanonicalSequence::new();
    for element in [1, 1, 2] {
        sequence.admit_related(element, |previous, next| previous <= next);
    }
    assert_eq!(sequence.finish(), Ok(()));
}
