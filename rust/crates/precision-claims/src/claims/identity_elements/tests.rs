use std::{
    cell::Cell,
    io::{Error, ErrorKind},
    ops::ControlFlow,
};

use sha2::{Digest, Sha256};

use super::IdentityElements;
use crate::claims::IdHasher;

#[derive(Debug)]
struct RefusingElements<'calls> {
    refuse_count: bool,
    visits: &'calls Cell<usize>,
}

impl IdentityElements for RefusingElements<'_> {
    type Element = u64;
    type Error = Error;
    type Stop = ();

    fn element_count(&self) -> Result<ControlFlow<(), u64>, Self::Error> {
        if self.refuse_count {
            Err(ErrorKind::TimedOut.into())
        } else {
            Ok(ControlFlow::Continue(1))
        }
    }

    fn visit_elements(
        self,
        visitor: &mut dyn FnMut(Self::Element),
    ) -> Result<ControlFlow<()>, Self::Error> {
        self.visits.set(self.visits.get() + 1);
        visitor(42);
        Err(ErrorKind::WouldBlock.into())
    }
}

#[test]
fn exact_iterator_count_and_element_frames_match_independent_bytes() {
    let values = [0, 1, u64::MAX];
    let domain = "fixed-identity-elements";
    let mut actual = IdHasher::new(domain);
    assert_eq!(
        actual
            .elements_from(values.into_iter(), IdHasher::number)
            .unwrap(),
        ControlFlow::Continue(())
    );
    let mut expected = Sha256::new();
    expected.update((domain.len() as u64).to_be_bytes());
    expected.update(domain.as_bytes());
    expected.update((values.len() as u64).to_be_bytes());
    for value in values {
        expected.update(value.to_be_bytes());
    }
    assert_eq!(actual.finish(), <[u8; 32]>::from(expected.finalize()));
}

#[test]
fn original_count_and_post_element_refusals_are_preserved() {
    for refuse_count in [true, false] {
        let visits = Cell::new(0);
        let mut hasher = IdHasher::new("element-refusal");
        let error = hasher
            .elements_from(
                RefusingElements {
                    refuse_count,
                    visits: &visits,
                },
                IdHasher::number,
            )
            .unwrap_err();
        if refuse_count {
            assert_eq!(error.kind(), ErrorKind::TimedOut);
            assert_eq!(visits.get(), 0);
        } else {
            assert_eq!(error.kind(), ErrorKind::WouldBlock);
            assert_eq!(visits.get(), 1);
        }
    }
}

#[test]
fn stopped_element_replay_remains_a_stop() {
    struct StoppedElements;

    impl IdentityElements for StoppedElements {
        type Element = u64;
        type Error = std::convert::Infallible;
        type Stop = ();

        fn element_count(&self) -> Result<ControlFlow<(), u64>, Self::Error> {
            Ok(ControlFlow::Continue(1))
        }

        fn visit_elements(
            self,
            _: &mut dyn FnMut(Self::Element),
        ) -> Result<ControlFlow<()>, Self::Error> {
            Ok(ControlFlow::Break(()))
        }
    }

    let mut hasher = IdHasher::new("stopped-identity-elements");
    assert_eq!(
        hasher
            .elements_from(StoppedElements, IdHasher::number)
            .unwrap(),
        ControlFlow::Break(())
    );
}

#[test]
fn range_frames_preserve_count_stage_start_and_length() {
    use precision_binary_model::{FileOffset, StageAddress, StageRange, VirtualAddress};

    let domain = "range-identity-elements";
    let ranges = [
        StageRange::new(StageAddress::FileImage(FileOffset::new(7)), 9).unwrap(),
        StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(7)), 11).unwrap(),
    ];
    let mut actual = IdHasher::new(domain);
    actual.ranges(ranges.into_iter());
    let mut expected = Sha256::new();
    expected.update((domain.len() as u64).to_be_bytes());
    expected.update(domain.as_bytes());
    expected.update(2_u64.to_be_bytes());
    for (stage, length) in [("file_image", 9_u64), ("runtime_image", 11_u64)] {
        expected.update((stage.len() as u64).to_be_bytes());
        expected.update(stage.as_bytes());
        expected.update(7_u64.to_be_bytes());
        expected.update(length.to_be_bytes());
    }
    assert_eq!(actual.finish(), <[u8; 32]>::from(expected.finalize()));
}
