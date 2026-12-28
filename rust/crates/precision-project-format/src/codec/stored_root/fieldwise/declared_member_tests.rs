use super::super::positions::{CompactLayout, CompactScalarMember, PositionSlots};
use super::*;
use crate::codec::source::{SourceMode, visit_source};
use precision_resource_bounds::ResourceBounds;

struct ParentLayout;

impl CompactLayout for ParentLayout {
    const SCALAR_OBJECTS: &'static [CompactScalarMember] = &[];
    const DECLARED_MEMBER: Option<(usize, &'static [&'static str])> = Some((0, &["a", "b"]));
    const FIRST_LITERAL: Option<super::super::StoredFirstText> =
        Some(super::super::StoredFirstText::bounded::<
            precision_attribution::ClientKind,
        >());
}

#[test]
fn a_lent_reply_admits_the_transferred_layout_guard_at_the_exact_boundary() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};

    let guard = size_of::<MemoryReservation<'_, '_, ResourceBounds>>() as u64;
    let tracking = size_of::<u64>() as u64;
    let payload = 2 * tracking;
    let limit = guard + payload + guard;
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    let memory = ScopedMemory::new(&bounds);
    let reply = memory.reserve(guard).unwrap();
    let mut opening = memory.reserve(guard + payload).unwrap();

    assert!(matches!(
        transfer_opening_layout::<_, false>(&mut opening, payload, tracking),
        Err(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            ..
        })
    ));
    assert_eq!(memory.retained_bytes(), limit);

    let layout = transfer_opening_layout::<_, true>(&mut opening, payload, tracking).unwrap();
    assert_eq!(opening.retained_bytes(), guard);
    assert_eq!(layout.retained_bytes(), payload - tracking);
    assert_eq!(reply.retained_bytes(), guard);
    assert_eq!(memory.retained_bytes(), limit - tracking);
    drop(layout);
    drop(opening);
    drop(reply);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn grammar_proves_scalar_objects_before_observing_the_terminal_member() {
    const SCALARS: &[super::super::StoredScalar] = &[
        super::super::StoredScalar::Sha256,
        super::super::StoredScalar::DecimalString,
    ];
    const FIELDS: &[&str] = &["digest", "revision"];
    struct RootLayout;
    impl CompactLayout for RootLayout {
        const SCALAR_OBJECTS: &'static [CompactScalarMember] = &[(0, FIELDS, SCALARS)];
        const DECLARED_MEMBER: Option<(usize, &'static [&'static str])> = Some((1, &["a", "b"]));
        const FIRST_LITERAL: Option<super::super::StoredFirstText> =
            Some(super::super::StoredFirstText::bounded::<
                precision_attribution::ClientKind,
            >());
    }

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let available = 128;
    let digest = "a".repeat(64);
    for (decimal, expected) in [
        ("\":\"18446744073709551615", true),
        ("\":\"18446744073709551616", false),
        ("\":\"01", false),
        ("\": \"1", false),
    ] {
        let scalar = format!(r#"{{"digest":"{digest}","revision{decimal}"}}"#);
        let source = format!(r#"{{"scalar":{scalar},"tail":{{"a":"original","b":0}}}}"#);
        let mut observed =
            DeclaredRootObservation::<ObservedStoredPositions<2, RootLayout>, 2>::new();
        let mut frame = memory.reserve(available as u64).unwrap();
        observed.positions.begin_grammar_literals(available);
        assert!(observed.positions.has_grammar_literals());
        visit_source(
            source.as_bytes(),
            &memory,
            SourceMode::Document,
            &mut |event| {
                observed.observe(source.as_bytes(), &["scalar", "tail"], &event);
                Ok::<_, Infallible>(ControlFlow::Continue(()))
            },
        )
        .unwrap();
        assert!(observed.complete());
        assert!(
            observed
                .positions
                .proved_scalar_object(0, FIELDS, SCALARS)
                .is_none()
        );
        let outcome = super::super::value::checkpoint_declared_layout_in::<_, _, 2, true>(
            source.as_bytes(),
            0,
            &mut observed.positions,
            available,
            &mut frame,
        )
        .unwrap();
        assert!(outcome.is_continue());
        assert_eq!(
            observed
                .positions
                .proved_scalar_object(0, FIELDS, SCALARS)
                .is_some(),
            expected
        );
        let terminal = source.find(r#"{"a":"original""#).unwrap();
        observed
            .positions
            .prove_declared_first_literal(source.as_bytes(), available);
        assert!(
            observed
                .positions
                .proved_declared_first_literal(terminal, &["a", "b"])
                .is_some()
        );
    }
}

#[test]
fn declared_child_has_exact_names_and_endpoint_from_the_original_grammar() {
    let expected = br#"{"child":{"a":{"b":0},"b":1},"other":2}"#;
    let child = br#"{"a":{"b":0},"b":1}"#;
    let start = br#"{"child":"#.len();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    for (bytes, endpoint) in [
        (expected.as_slice(), u16::try_from(start + child.len()).ok()),
        (br#"{"child":{"b":1,"a":0},"other":2}"#.as_slice(), None),
        (
            br#"{"child":{"a":0,"\u0062":1},"other":2}"#.as_slice(),
            None,
        ),
        (
            br#"{"child":{"a":0,"b":1,"b":2},"other":2}"#.as_slice(),
            None,
        ),
        (br#"{"child":{"a":0},"other":2}"#.as_slice(), None),
    ] {
        let mut observed =
            DeclaredRootObservation::<ObservedStoredPositions<2, ParentLayout>, 2>::new();
        visit_source(bytes, &memory, SourceMode::Document, &mut |event| {
            observed.observe(bytes, &["child", "other"], &event);
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        })
        .unwrap();
        assert!(observed.complete());
        assert_eq!(
            observed
                .positions
                .proved_declared_member_end(start, &["a", "b"]),
            endpoint
        );
        assert_eq!(
            observed
                .positions
                .proved_declared_member_end(start + 1, &["a", "b"]),
            None
        );
        assert_eq!(
            observed
                .positions
                .proved_declared_member_end(start, &["b", "a"]),
            None
        );
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn declared_first_literal_requires_its_original_canonical_child_and_reply() {
    let children: &[(&[u8], bool)] = &[
        (br#"{"child":{"a":"original","b":0},"other":1}"#, true),
        (br#"{"child":{"a":"ori\u0067inal","b":0},"other":1}"#, false),
        (br#"{"child":{"a":" original","b":0},"other":1}"#, false),
        (br#"{"child":{"a":"original","x":0},"other":1}"#, false),
    ];
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let prefix = br#"{"child":"#;
    let workspace = ObservedStoredPositions::<2, ParentLayout>::first_literal_proof_workspace();
    assert!(
        workspace <= 82,
        "the original catalogue selector lends 82 bytes"
    );
    for &(bytes, expected) in children {
        let mut observed =
            DeclaredRootObservation::<ObservedStoredPositions<2, ParentLayout>, 2>::new();
        visit_source(bytes, &memory, SourceMode::Document, &mut |event| {
            observed.observe(bytes, &["child", "other"], &event);
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        })
        .unwrap();
        let names = &["a", "b"];
        observed
            .positions
            .prove_declared_first_literal(bytes, workspace - 1);
        assert!(
            observed
                .positions
                .proved_declared_first_literal(prefix.len(), names)
                .is_none()
        );
        let reply = memory.reserve(workspace as u64).unwrap();
        observed
            .positions
            .prove_declared_first_literal(bytes, usize::try_from(reply.retained_bytes()).unwrap());
        let result = observed
            .positions
            .proved_declared_first_literal(prefix.len(), names);
        assert_eq!(result.is_some(), expected);
        if let Some((start, end)) = result {
            assert_eq!(
                &bytes[usize::from(start)..usize::from(end)],
                br#""original""#
            );
        }
        assert!(
            observed
                .positions
                .proved_declared_first_literal(prefix.len() + 1, names)
                .is_none()
        );
        drop(reply);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
