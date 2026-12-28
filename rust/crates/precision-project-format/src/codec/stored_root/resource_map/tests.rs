use precision_resource_bounds::{
    LiveMemoryReservation, ResourceBoundError, ResourceBounds, RunAttestation,
};

use super::*;
use crate::{EmissionMode, open_stored_root};

#[test]
fn canonical_resource_limits_lend_original_bytes_and_release_their_grant() {
    let limits = br#"{"entry-count":"18446744073709551615","pass-memory":"0"}"#;
    assert_eq!(
        prove_prefix(limits, 78).map(|length| usize::from(length.get())),
        Some(limits.len())
    );
    assert_eq!(prove_prefix(limits, 0), None);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let ControlFlow::Continue(Some(map)) = open_stored_resource_map(limits, &memory).unwrap()
    else {
        panic!("canonical limits must be recognized");
    };
    let expected = [ResourceBound::EntryCount, ResourceBound::PassMemory];
    assert!(map.bounds().eq(expected));
    assert!(std::ptr::eq(map.bytes(), limits.as_slice()));
    assert_eq!(
        memory.retained_bytes(),
        32 + size_of::<StoredResourceMap<'_, '_, '_, ResourceBounds>>() as u64
    );
    let ControlFlow::Continue(original) =
        open_stored_root::<RunAttestation, _>(limits, EmissionMode::Record, &memory).unwrap()
    else {
        panic!("ordinary model stopped");
    };
    assert_eq!(original.identity_bytes(), map.bytes());
    drop(map);
    assert_eq!(memory.retained_bytes(), 32);
    let workspace = StoredResourceMembership::workspace::<ResourceBounds>() as u64;
    let phase = memory.reserve(workspace).unwrap();
    let ControlFlow::Continue(Some(membership)) =
        StoredResourceMembership::read(limits, &phase).unwrap()
    else {
        panic!("the admitted scan must read the same resource names");
    };
    assert!(membership.bounds().eq(expected));
    assert!(matches!(
        StoredResourceMembership::read(br"{} {}", &phase).unwrap(),
        ControlFlow::Continue(None)
    ));
    assert!(matches!(
        StoredResourceMembership::read(limits, &sibling).unwrap(),
        ControlFlow::Continue(None)
    ));
    assert_eq!(memory.retained_bytes(), 32 + workspace);
    drop(phase);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn funded_membership_keeps_the_active_source_checks() {
    let bytes = br#"{"entry-count":"1","pass-memory":"0"}"#;
    let second = br#"{"entry-count":"1","#.len();
    let admission = CheckpointAdmission {
        bounds: ResourceBounds::default(),
        calls: std::cell::Cell::new(0),
        deny: std::cell::Cell::new(usize::MAX),
    };
    let memory = ScopedMemory::new(&admission);
    let workspace = StoredResourceMembership::checkpoint_workspace::<CheckpointAdmission>() as u64;
    let mut phase = memory.reserve(workspace).unwrap();
    for (call, expected) in [0, 1, second, bytes.len()].into_iter().enumerate() {
        admission.calls.set(0);
        admission.deny.set(call);
        let refusal =
            StoredResourceMembership::read_checkpointed(bytes, &mut phase, workspace).unwrap_err();
        assert!(matches!(refusal, SourceError::Admission { offset, .. } if offset == expected));
        assert_eq!(memory.retained_bytes(), workspace);
    }
    admission.calls.set(0);
    admission.deny.set(usize::MAX);
    let ControlFlow::Continue(Some(membership)) =
        StoredResourceMembership::read_checkpointed(bytes, &mut phase, workspace).unwrap()
    else {
        panic!("the admitted scan did not deliver membership");
    };
    assert!(
        membership
            .bounds()
            .eq([ResourceBound::EntryCount, ResourceBound::PassMemory])
    );
    assert_eq!(admission.calls.get(), 4);
    assert_eq!(memory.retained_bytes(), workspace);
    admission.calls.set(0);
    admission.deny.set(1);
    let refusal =
        StoredResourceMembership::read_checkpointed(b"{} {}", &mut phase, workspace).unwrap_err();
    assert!(matches!(refusal, SourceError::Admission { offset: 2, .. }));
    assert_eq!(memory.retained_bytes(), workspace);
    admission.calls.set(0);
    admission.deny.set(usize::MAX);
    assert!(matches!(
        StoredResourceMembership::read_checkpointed(b"{} {}", &mut phase, workspace).unwrap(),
        ControlFlow::Continue(None)
    ));
    assert_eq!(admission.calls.get(), 2);
    assert_eq!(memory.retained_bytes(), workspace);
    drop(phase);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn noncanonical_or_unknown_resource_members_do_not_issue_proofs() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (input, prefix) in [
        (br#"{"unknown":"1"}"#.as_slice(), None),
        (br#"{"pass-memory":"01"}"#, None),
        (br#"{"pass-memory":"18446744073709551616"}"#, None),
        (br#"{"pass-memory":1}"#, None),
        (br#"{"pass-memory":"-1"}"#, None),
        (br#"{"pass-memory":"1","pass-memory":"2"}"#, None),
        (br#"{"pass-memory":"1","entry-count":"2"}"#, None),
        (br#"{"pass-memory":"1",}"#, None),
        (br"{} {}", Some(2)),
        (br"{} ", Some(2)),
    ] {
        assert!(
            matches!(
                open_stored_resource_map(input, &memory).unwrap(),
                ControlFlow::Continue(None)
            ),
            "{input:?}"
        );
        assert_eq!(memory.retained_bytes(), 0);
        assert_eq!(
            prove_prefix(input, usize::MAX).map(NonZeroU16::get),
            prefix,
            "{input:?}"
        );
    }
}

#[test]
fn providers_that_require_individual_source_grants_keep_the_ordinary_model() {
    let limits = br#"{"entry-count":"1"}"#;
    let provider = IndividualScratch {
        bounds: ResourceBounds::default(),
    };
    let memory = ScopedMemory::new(&provider);
    let sibling = memory.reserve(32).unwrap();
    assert!(matches!(
        open_stored_resource_map(limits, &memory).unwrap(),
        ControlFlow::Continue(None)
    ));
    assert!(open_stored_root::<RunAttestation, _>(limits, EmissionMode::Record, &memory).is_err());
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn proved_resource_prefix_preserves_the_original_checkpoint_offsets() {
    let bytes = br#"{"bounds":{"entry-count":"1","pass-memory":"0"},"other":9}"#;
    let origin = br#"{"bounds":"#.len();
    let length = prove_prefix(&bytes[origin..], usize::MAX).unwrap().get();
    let start = u16::try_from(origin).unwrap();
    let end = start + length;
    let second = origin + br#"{"entry-count":"1","#.len();
    let expected = [origin, origin + 1, second, usize::from(end), origin];
    let admission = CheckpointAdmission {
        bounds: ResourceBounds::default(),
        calls: std::cell::Cell::new(0),
        deny: std::cell::Cell::new(usize::MAX),
    };
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(bytes, &memory).unwrap();
    let retained = memory.retained_bytes();
    for (index, expected) in expected.into_iter().enumerate() {
        admission.calls.set(0);
        admission.deny.set(index);
        let error = replay_proved_prefix(&document, (start, end)).unwrap_err();
        assert!(matches!(error, SourceError::Admission {
            offset,
            source: ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory, limit: 0, attempted: 1,
            },
        } if offset == expected));
        assert_eq!(memory.retained_bytes(), retained);
    }
    admission.calls.set(0);
    admission.deny.set(usize::MAX);
    assert!(
        replay_proved_prefix(&document, (start, end))
            .unwrap()
            .is_continue()
    );
    assert_eq!(admission.calls.get(), expected.len());
    assert_eq!(memory.retained_bytes(), retained);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

struct CheckpointAdmission {
    bounds: ResourceBounds,
    calls: std::cell::Cell<usize>,
    deny: std::cell::Cell<usize>,
}

impl ResourceAdmission for CheckpointAdmission {
    type Error = ResourceBoundError;
    type Registration = ();

    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
        cause
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        self.bounds.check(bound, attempted)
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        self.bounds.checked_total(bound, current, additional)
    }

    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        (): &mut (),
    ) -> Result<(), Self::Error> {
        self.bounds
            .checked_total(ResourceBound::PassMemory, current, additional)
            .map(|_| ())
    }

    fn shares_live_and_source_admission(&self) -> bool {
        true
    }

    fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
        let call = self.calls.get();
        self.calls.set(call + 1);
        Some(ResourceBound::PassMemory.check(0, u64::from(call == self.deny.get())))
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
        resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        reservations.continue_live(resume);
        Ok(())
    }
}

struct IndividualScratch {
    bounds: ResourceBounds,
}

impl ResourceAdmission for IndividualScratch {
    type Error = ResourceBoundError;

    type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;
    fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
        cause
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        self.bounds.check(bound, attempted)
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, Self::Error> {
        self.bounds.checked_total(bound, current, additional)
    }

    fn admit_source_scratch(
        &self,
        current: u64,
        additional: u64,
        _: &mut Option<LiveMemoryReservation>,
    ) -> Result<(), Self::Error> {
        Err(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: current,
            attempted: current + additional,
        })
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
        resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        reservations.continue_live(resume);
        Ok(())
    }
}
