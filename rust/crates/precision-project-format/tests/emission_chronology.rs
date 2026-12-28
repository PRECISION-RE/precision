//! Canonical emission retains chronological refusals across nested providers.
#![forbid(unsafe_code)]
#![cfg(test)]
use precision_project_format::{
    ByteSink, EmissionError, EmissionMode, EmissionSink, emit_scoped, emit_scoped_until,
    encode_scoped,
};
use precision_wire_model::{
    MemberVisitor, NodeVisitor, ProjectionError, WireNode, WireObject, WireSequence, WireText,
    WireValue, project,
};
use std::{cell::Cell, ops::ControlFlow};

#[test]
fn cancellation_inside_text_prevents_later_character_emission() {
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        let mut sink = ByteSink::default();
        let mut checkpoints = 0;
        let error = emit_scoped_until(&"abcd", mode, &mut sink, &mut || {
            checkpoints += 1;
            if checkpoints == 3 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .unwrap_err();
        assert!(matches!(error, EmissionError::Stopped));
        assert_eq!(sink.into_bytes(), b"\"a");
    }
}

#[test]
fn cancellation_inside_member_ordering_prevents_member_emission() {
    #[derive(Debug)]
    struct Names<'a>(&'a Cell<usize>);
    impl WireValue for Names<'_> {
        fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            visitor(WireNode::Object(self))
        }
    }
    impl WireObject for Names<'_> {
        fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
            self.0.set(self.0.get() + 1);
            visitor(WireText::Utf8("aaaaaaaaa"), WireNode::Boolean(true))?;
            self.0.set(self.0.get() + 1);
            visitor(WireText::Utf8("aaaaaaaab"), WireNode::Boolean(false))
        }
    }
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        let mut sink = ByteSink::default();
        let mut checkpoints = 0;
        let visits = Cell::new(0);
        let error = emit_scoped_until(&Names(&visits), mode, &mut sink, &mut || {
            checkpoints += 1;
            if checkpoints == 6 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .unwrap_err();
        assert!(matches!(error, EmissionError::Stopped));
        assert_eq!(visits.get(), 3);
        assert_eq!(sink.into_bytes(), b"{");
    }
}

#[derive(Debug)]
struct ZeroRoot;
impl WireValue for ZeroRoot {
    fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
}
fn nested_fault() {
    assert_eq!(
        project(&ZeroRoot, &mut |_| ControlFlow::Continue(())),
        Err(ProjectionError::ZeroRoot)
    );
}
#[derive(Debug, Clone, Copy)]
enum Scenario {
    Healthy,
    ProtocolThenUnsafe,
    SinkThenProtocol,
}
#[derive(Debug)]
struct Elements<'a> {
    scenario: Scenario,
    later: &'a Cell<usize>,
}
impl WireValue for Elements<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}
impl WireSequence for Elements<'_> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        match self.scenario {
            Scenario::Healthy => visitor(WireNode::Unsigned(7)),
            Scenario::ProtocolThenUnsafe => {
                nested_fault();
                let flow = visitor(WireNode::Unsigned(9_007_199_254_740_992));
                self.later.set(self.later.get() + 1);
                flow
            }
            Scenario::SinkThenProtocol => {
                let _ = visitor(WireNode::Unsigned(7));
                assert_eq!(
                    project(&ZeroRoot, &mut |_| ControlFlow::Continue(())),
                    Ok(precision_wire_model::Projection::Stopped)
                );
                self.later.set(self.later.get() + 1);
                let _ = visitor(WireNode::Unsigned(8));
                ControlFlow::Continue(())
            }
        }
    }
}
#[derive(Debug, Default)]
struct RefuseElement {
    calls: usize,
}
impl EmissionSink for RefuseElement {
    fn accept(&mut self, _: &[u8]) -> Result<(), EmissionError> {
        self.calls += 1;
        if self.calls == 2 {
            Err(EmissionError::Mismatch)
        } else {
            Ok(())
        }
    }
}
#[test]
fn earlier_protocol_precedes_unsafe_integer_and_blocks_later_sink_effects() {
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        let later = Cell::new(0);
        let value = Elements {
            scenario: Scenario::ProtocolThenUnsafe,
            later: &later,
        };
        let mut sink = ByteSink::default();
        let error = emit_scoped(&value, mode, &mut sink).unwrap_err();
        assert!(
            matches!(error, EmissionError::Projection(ProjectionError::ZeroRoot)),
            "original protocol: {error:?}"
        );
        assert_eq!(sink.into_bytes(), b"[");
        assert_eq!(encode_scoped(&vec![7_u8], mode).unwrap(), b"[7]");
    }
}
#[test]
fn earlier_sink_refusal_precedes_late_protocol_and_blocks_every_later_write() {
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        let later = Cell::new(0);
        let value = Elements {
            scenario: Scenario::SinkThenProtocol,
            later: &later,
        };
        let mut sink = RefuseElement::default();
        let error = emit_scoped(&value, mode, &mut sink).unwrap_err();
        assert!(
            matches!(error, EmissionError::Mismatch),
            "original sink: {error:?}"
        );
        assert_eq!(sink.calls, 2, "no write after the first sink refusal");
        assert_eq!(later.get(), 1);
        assert_eq!(encode_scoped(&vec![7_u8], mode).unwrap(), b"[7]");
    }
}
#[test]
fn healthy_borrowed_sequence_matches_owned_canonical_bytes() {
    let later = Cell::new(0);
    let value = Elements {
        scenario: Scenario::Healthy,
        later: &later,
    };
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        assert_eq!(
            encode_scoped(&value, mode).unwrap(),
            encode_scoped(&vec![7_u8], mode).unwrap()
        );
    }
    assert_eq!(later.get(), 0);
}

#[derive(Debug)]
struct FaultyObject;
impl WireValue for FaultyObject {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}
impl precision_wire_model::WireObject for FaultyObject {
    fn visit_members(
        &self,
        visitor: &mut precision_wire_model::MemberVisitor<'_>,
    ) -> ControlFlow<()> {
        nested_fault();
        visitor(
            precision_wire_model::WireText::Utf8("x"),
            WireNode::Unsigned(9_007_199_254_740_992),
        )
    }
}
#[derive(Debug)]
struct FaultyCharacters(Scenario);
impl WireValue for FaultyCharacters {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Text(precision_wire_model::WireText::Characters(
            self,
        )))
    }
}
impl precision_wire_model::WireCharacters for FaultyCharacters {
    fn utf8_len(&self) -> usize {
        2
    }
    fn visit_characters(
        &self,
        visitor: &mut precision_wire_model::CharacterVisitor<'_>,
    ) -> ControlFlow<()> {
        match self.0 {
            Scenario::ProtocolThenUnsafe => {
                nested_fault();
                visitor('a')
            }
            Scenario::SinkThenProtocol => {
                let _ = visitor('a');
                assert_eq!(
                    project(&ZeroRoot, &mut |_| ControlFlow::Continue(())),
                    Ok(precision_wire_model::Projection::Stopped)
                );
                let _ = visitor('b');
                ControlFlow::Continue(())
            }
            Scenario::Healthy => {
                visitor('a')?;
                visitor('b')
            }
        }
    }
}
#[test]
fn member_and_character_protocols_prevent_every_later_sink_effect() {
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        let mut sink = ByteSink::default();
        assert!(matches!(
            emit_scoped(&FaultyObject, mode, &mut sink),
            Err(EmissionError::Projection(ProjectionError::ZeroRoot))
        ));
        assert_eq!(sink.into_bytes(), b"{");
        let mut sink = ByteSink::default();
        assert!(matches!(
            emit_scoped(
                &FaultyCharacters(Scenario::ProtocolThenUnsafe),
                mode,
                &mut sink
            ),
            Err(EmissionError::Projection(ProjectionError::ZeroRoot))
        ));
        assert_eq!(sink.into_bytes(), b"\"");
        let mut sink = RefuseElement::default();
        assert!(matches!(
            emit_scoped(
                &FaultyCharacters(Scenario::SinkThenProtocol),
                mode,
                &mut sink
            ),
            Err(EmissionError::Mismatch)
        ));
        assert_eq!(sink.calls, 2);
        assert_eq!(
            encode_scoped(&FaultyCharacters(Scenario::Healthy), mode).unwrap(),
            b"\"ab\""
        );
    }
}
