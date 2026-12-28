use std::{num::IntErrorKind, ops::ControlFlow};

use precision_wire_model::{
    CollectionSourceError, ModelProjectionError, ModelVisitError, ScalarSourceError, SourceContext,
    SourceNode, source_sequence_root,
};
use sha2::{Digest, Sha256};

use super::{ContentProjectionError, SourceIdentityElements};
use crate::{
    claims::IdHasher,
    test_support::{ScratchLedger, SourceNumbers},
};

mod changing_numbers;

#[test]
fn fixed_source_elements_keep_their_result_grant_until_shared_hash_consumption() {
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let sibling = context.reserve(1, 32).unwrap();
    let provider = SourceNumbers(&["1", "2", "3"]);
    let mut actual = None;
    let flow = source_sequence_root(&provider, &mut |source| {
        let ControlFlow::Continue(elements) =
            SourceIdentityElements::<u64>::new(&context, source, "values").unwrap()
        else {
            panic!("valid source stopped");
        };
        assert_eq!(
            ledger.retained(),
            32 + std::mem::size_of::<SourceIdentityElements<'_, '_, u64>>() as u64
        );
        let mut hasher = IdHasher::new("fixed-source-elements");
        assert_eq!(
            hasher.elements_from(elements, IdHasher::number).unwrap(),
            ControlFlow::Continue(())
        );
        actual = Some(hasher.finish());
        assert_eq!(ledger.retained(), 32);
        ControlFlow::Continue(())
    });
    assert_eq!(flow, ControlFlow::Continue(()));
    let domain = "fixed-source-elements";
    let mut expected = Sha256::new();
    expected.update((domain.len() as u64).to_be_bytes());
    expected.update(domain.as_bytes());
    expected.update(3_u64.to_be_bytes());
    for value in [1_u64, 2, 3] {
        expected.update(value.to_be_bytes());
    }
    assert_eq!(actual, Some(<[u8; 32]>::from(expected.finalize())));
    drop(sibling);
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn a_late_fixed_model_refusal_retains_its_index_type_and_numeric_cause() {
    let ledger = ScratchLedger::default();
    let context = SourceContext::charged(&ledger);
    let provider = SourceNumbers(&["1", "2", "256"]);
    let flow = source_sequence_root(&provider, &mut |source| {
        let error = SourceIdentityElements::<u8>::new(&context, source, "values").unwrap_err();
        let ContentProjectionError::PreparedField { field, source, .. } = error else {
            panic!("unexpected fixed-element refusal: {error:?}");
        };
        assert_eq!(field, "values");
        let source = std::error::Error::source(&source).unwrap().downcast_ref::<CollectionSourceError<
            ModelVisitError<ScalarSourceError, ContentProjectionError>,
        >>().unwrap();
        let CollectionSourceError::Element {
            index,
            source:
                ModelVisitError::Model(ModelProjectionError::Domain {
                    source: ScalarSourceError::Integer { target, source },
                }),
        } = source
        else {
            panic!("unexpected indexed model refusal: {source:?}");
        };
        assert_eq!((*index, *target), (2, "u8"));
        assert_eq!(source.kind(), &IntErrorKind::PosOverflow);
        ControlFlow::Continue(())
    });
    assert_eq!(flow, ControlFlow::Continue(()));
    assert_eq!(ledger.retained(), 0);
}

#[test]
fn result_admission_precedes_even_the_source_shape_check() {
    assert!(matches!(
        SourceIdentityElements::<u64>::new(&SourceContext::refusing(), SourceNode::Null, "values"),
        Err(ContentProjectionError::Scratch(_))
    ));
}

#[test]
fn changed_replay_counts_preserve_the_complete_or_indexed_original_cause() {
    for replay_length in [1, 3] {
        let ledger = ScratchLedger::default();
        let context = SourceContext::charged(&ledger);
        let provider = changing_numbers::ChangingNumbers {
            replay_length,
            visits: std::cell::Cell::new(0),
        };
        let flow = source_sequence_root(&provider, &mut |source| {
            let ControlFlow::Continue(elements) =
                SourceIdentityElements::<u64>::new(&context, source, "values").unwrap()
            else {
                panic!("valid source stopped");
            };
            let mut hasher = IdHasher::new("changed-source-elements");
            let error = hasher
                .elements_from(elements, IdHasher::number)
                .unwrap_err();
            if replay_length == 1 {
                assert!(matches!(
                    error,
                    ContentProjectionError::CountMismatch {
                        field: "values",
                        declared: 2,
                        actual: 1,
                    }
                ));
            } else {
                let ContentProjectionError::PreparedField { field, source, .. } = error else {
                    panic!("unexpected replay count refusal: {error:?}");
                };
                assert_eq!(field, "values");
                let source = std::error::Error::source(&source)
                    .unwrap()
                    .downcast_ref::<CollectionSourceError<
                        ModelVisitError<ScalarSourceError, ContentProjectionError>,
                    >>()
                    .unwrap();
                assert!(matches!(
                    source,
                    CollectionSourceError::Element {
                        index: 2,
                        source: ModelVisitError::Visitor {
                            source: ContentProjectionError::CountExceeded {
                                field: "values",
                                declared: 2,
                                observed: 3,
                            },
                        },
                    }
                ));
            }
            ControlFlow::Continue(())
        });
        assert_eq!(flow, ControlFlow::Continue(()));
        assert_eq!(ledger.retained(), 0);
    }
}
