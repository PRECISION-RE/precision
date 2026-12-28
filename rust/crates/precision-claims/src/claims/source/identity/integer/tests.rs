use std::{cell::Cell, ops::ControlFlow};

use precision_wire_model::{NodeVisitor, ProjectionError, SourceContext, WireNode, WireSequence};
use sha2::{Digest, Sha256};

use super::{IntegerIdentity, IntegerIdentityError};
use crate::{
    claims::IdHasher,
    test_support::{ScratchLedger, SourceNumbers},
};

#[derive(Debug)]
struct Bytes<'value> {
    values: &'value [u64],
    visits: Cell<usize>,
    replay_length: Option<usize>,
    signed: bool,
    stopped: bool,
}

impl<'value> Bytes<'value> {
    fn new(values: &'value [u64]) -> Self {
        Self {
            values,
            visits: Cell::new(0),
            replay_length: None,
            signed: false,
            stopped: false,
        }
    }
}

impl WireSequence for Bytes<'_> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        let visit = self.visits.get();
        self.visits.set(visit + 1);
        let length = if visit == 0 {
            self.values.len()
        } else {
            self.replay_length.unwrap_or(self.values.len())
        };
        for value in self.values.iter().cycle().take(length) {
            let node = if self.signed {
                WireNode::Signed(0)
            } else {
                WireNode::Unsigned(*value)
            };
            visitor(node)?;
        }
        if self.stopped {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

#[test]
fn original_bytes_match_the_independent_integer_frame_with_a_live_sibling() {
    let mut values = vec![1_u64; 65537];
    values[1..].fill(0);
    let sequence = Bytes::new(&values);
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let sibling = context.reserve(1, 32).unwrap();
    let ControlFlow::Continue(integer) = IntegerIdentity::new(&context, &sequence).unwrap() else {
        panic!("valid integer stopped");
    };
    assert_eq!(
        ledger.retained(),
        32 + std::mem::size_of::<IntegerIdentity<'_, '_>>() as u64
    );
    let domain = "borrowed-integer-identity";
    let mut actual = IdHasher::new(domain);
    assert_eq!(
        actual.integer_from(integer).unwrap(),
        ControlFlow::Continue(())
    );
    assert_eq!(ledger.retained(), 32);
    let mut expected = Sha256::new();
    expected.update((domain.len() as u64).to_be_bytes());
    expected.update(domain.as_bytes());
    expected.update((values.len() as u64).to_be_bytes());
    for value in &values {
        expected.update([u8::try_from(*value).unwrap()]);
    }
    assert_eq!(actual.finish(), <[u8; 32]>::from(expected.finalize()));
    assert_eq!(sequence.visits.get(), 2);
    drop(sibling);
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn original_byte_range_and_unsigned_kind_refusals_remain_distinct() {
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let sequence = Bytes::new(&[1, 256]);
    let error = IntegerIdentity::new(&context, &sequence).unwrap_err();
    let IntegerIdentityError::ByteRange { value, source } = error else {
        panic!("unexpected integer byte refusal: {error:?}");
    };
    assert_eq!(value, 256);
    assert_eq!(source, u8::try_from(256_u64).unwrap_err());
    let mut sequence = Bytes::new(&[1]);
    sequence.signed = true;
    assert!(matches!(
        IntegerIdentity::new(&context, &sequence),
        Err(IntegerIdentityError::NonUnsignedByte)
    ));
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn replay_length_changes_are_refused_before_finishing_an_identity() {
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    for replay_length in [1, 3] {
        let mut sequence = Bytes::new(&[1, 0]);
        sequence.replay_length = Some(replay_length);
        let ControlFlow::Continue(integer) = IntegerIdentity::new(&context, &sequence).unwrap()
        else {
            panic!("valid integer stopped");
        };
        let mut hasher = IdHasher::new("length-change");
        let error = hasher.integer_from(integer).unwrap_err();
        match error {
            IntegerIdentityError::LengthMismatch { declared, actual } => {
                assert_eq!((declared, actual, replay_length), (2, 1, 1));
            }
            IntegerIdentityError::LengthExceeded { declared, observed } => {
                assert_eq!((declared, observed, replay_length), (2, 3, 3));
            }
            other => panic!("unexpected replay refusal: {other:?}"),
        }
        assert_eq!(ledger.retained(), 0);
    }
}

#[test]
fn an_unrequested_producer_stop_is_not_a_complete_integer() {
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let mut sequence = Bytes::new(&[1, 0]);
    sequence.stopped = true;
    assert!(matches!(
        IntegerIdentity::new(&context, &sequence),
        Err(IntegerIdentityError::Projection(
            ProjectionError::ProducerStopped
        ))
    ));
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn result_admission_precedes_any_sequence_access() {
    let sequence = Bytes::new(&[1]);
    assert!(matches!(
        IntegerIdentity::new(&SourceContext::refusing(), &sequence),
        Err(IntegerIdentityError::Scratch(_))
    ));
    assert_eq!(sequence.visits.get(), 0);
}

#[test]
fn the_actual_integer_source_entrance_feeds_the_shared_identity_consumer() {
    use precision_types::IntegerValue;
    use precision_wire_model::{Projection, SourceModel, source_sequence_root, try_project};

    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let provider = SourceNumbers(&["255", "127"]);
    let mut actual = None;
    let flow = source_sequence_root(&provider, &mut |source| {
        let projected = IntegerValue::with_source(
            &precision_wire_model::ModelOperation::raw(&context),
            source,
            &mut |wire| {
                let projected = try_project(wire, &mut |node| {
                    let WireNode::Sequence(sequence) = node else {
                        panic!("integer source must project its declared sequence");
                    };
                    let ControlFlow::Continue(integer) =
                        IntegerIdentity::new(&context, sequence).unwrap()
                    else {
                        panic!("valid integer stopped");
                    };
                    let mut hasher = IdHasher::new("actual-integer-source");
                    assert_eq!(
                        hasher.integer_from(integer).unwrap(),
                        ControlFlow::Continue(())
                    );
                    actual = Some(hasher.finish());
                    Ok::<_, IntegerIdentityError>(ControlFlow::Continue(()))
                })
                .unwrap();
                assert_eq!(projected, Projection::Completed);
                ControlFlow::Continue(())
            },
        )
        .unwrap();
        assert_eq!(projected, Projection::Completed);
        ControlFlow::Continue(())
    });
    assert_eq!(flow, ControlFlow::Continue(()));
    let owned = IntegerValue::from_canonical_bytes_be(&[255, 127]).unwrap();
    let mut expected = IdHasher::new("actual-integer-source");
    assert_eq!(
        expected.integer_from(&owned).unwrap(),
        ControlFlow::Continue(())
    );
    assert_eq!(actual, Some(expected.finish()));
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn a_late_invalid_source_byte_precedes_any_identity_consumer() {
    use std::num::IntErrorKind;

    use precision_types::{IntegerSourceError, IntegerValue};
    use precision_wire_model::{
        CollectionSourceError, ScalarSourceError, SourceModel, source_sequence_root,
    };

    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let provider = SourceNumbers(&["1", "0", "256"]);
    let mut calls = 0;
    let flow = source_sequence_root(&provider, &mut |source| {
        let error = IntegerValue::with_source(
            &precision_wire_model::ModelOperation::raw(&context),
            source,
            &mut |_| {
                calls += 1;
                ControlFlow::Continue(())
            },
        )
        .unwrap_err();
        let IntegerSourceError::Sequence(CollectionSourceError::Element {
            index,
            source: ScalarSourceError::Integer { target, source },
        }) = error
        else {
            panic!("unexpected late numeric source refusal: {error:?}");
        };
        assert_eq!((index, target), (2, "u8"));
        assert_eq!(source.kind(), &IntErrorKind::PosOverflow);
        ControlFlow::Continue(())
    });
    assert_eq!(flow, ControlFlow::Continue(()));
    assert_eq!(calls, 0);
    assert_eq!(ledger.retained(), 0);
}
