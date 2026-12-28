use std::{cell::Cell, ops::ControlFlow};

use precision_wire_model::{
    CollectionSourceError, ModelOperation, ReleaseToken, ScratchAccount, ScratchRefusal,
    SourceConstruction, SourceContext, SourceNode, SourcePosition, SourceProvider,
    SourceScratchReceipt, SourceSequenceProvider, SourceVisitor, WireText, source_sequence_root,
};

use super::{Account, IntegerSourceError, IntegerValue};

#[derive(Debug)]
struct Bytes<'a> {
    nodes: &'a [&'a str],
    visited: Cell<usize>,
}

impl SourceProvider for Bytes<'_> {
    fn visit_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        self.visited.set(self.visited.get() + 1);
        let text = self.nodes[position.value()];
        if text.is_empty() {
            visitor(SourceNode::Text(WireText::Utf8(text)))
        } else {
            visitor(SourceNode::Number(text))
        }
    }
}

impl SourceSequenceProvider for Bytes<'_> {
    fn visit_element_positions(
        &self,
        visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        for position in 0..self.nodes.len() {
            visitor(SourcePosition::new(position))?;
        }
        ControlFlow::Continue(())
    }
}

#[derive(Debug, Default)]
struct Backing {
    total: Account,
    limit: u64,
    peak: Cell<u64>,
    live: Cell<u64>,
    stop_on_replacement: bool,
    stopped: Cell<bool>,
}

impl ScratchAccount for Backing {
    fn checkpoint(&self) -> ControlFlow<()> {
        if self.stopped.get() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    fn reserve(&self, count: u64, size: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
        if size == 1 && count > 1 {
            let next = self.live.get() + count;
            if next > self.limit {
                return Err(ScratchRefusal);
            }
            self.live.set(next);
            self.peak.set(next.max(self.peak.get()));
        }
        self.total.reserve(count, size)
    }

    fn release(&self, token: ReleaseToken, count: u64, size: u64) {
        if size == 1 && count > 1 {
            self.live.set(self.live.get() - count);
            if self.stop_on_replacement && self.live.get() > 0 {
                self.stopped.set(true);
            }
        }
        self.total.release(token, count, size);
    }

    fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
        self.total.admit_entries(count)
    }
}

fn construct(
    account: &Backing,
    nodes: &[&str],
    visited: usize,
) -> Result<ControlFlow<(), IntegerValue>, IntegerSourceError> {
    let source = Bytes {
        nodes,
        visited: Cell::new(0),
    };
    let context = SourceContext::charged(account);
    let sibling = context.reserve(1, 31).unwrap();
    let mut outcome = None;
    let _ = source_sequence_root(&source, &mut |node| {
        outcome = Some(IntegerValue::construct_direct(
            &ModelOperation::raw(&context),
            node,
        ));
        ControlFlow::Continue(())
    });
    assert_eq!(source.visited.get(), visited);
    assert_eq!(account.live.get(), 0);
    assert_eq!(account.total.0.get(), 31);
    drop(sibling);
    assert_eq!(account.total.0.get(), 0);
    outcome.unwrap()
}

#[test]
fn inline_bytes_need_no_heap_and_growth_requires_both_allocations() {
    for (length, peak) in [(1, 0), (9, 0), (10, 10), (11, 30), (21, 60)] {
        let account = Backing {
            limit: peak,
            ..Backing::default()
        };
        let nodes = vec!["127"; length];
        let value = construct(&account, &nodes, length)
            .unwrap()
            .continue_value()
            .unwrap();
        assert_eq!(value.signed_bytes_be(), vec![127; length]);
        assert_eq!(account.peak.get(), peak);
        if peak > 0 {
            let short = Backing {
                limit: peak - 1,
                ..Backing::default()
            };
            assert!(matches!(
                construct(&short, &nodes, length),
                Err(IntegerSourceError::Scratch(_))
            ));
        }
    }
}

#[test]
fn a_stop_while_releasing_the_first_backing_reaches_no_later_byte() {
    let account = Backing {
        limit: 30,
        stop_on_replacement: true,
        ..Backing::default()
    };
    assert!(matches!(
        construct(&account, &["1"; 12], 11),
        Ok(ControlFlow::Break(()))
    ));
    assert!(account.stopped.get());
}

#[test]
fn a_malformed_late_element_precedes_sign_validation_and_releases_the_spill() {
    let account = Backing {
        limit: 30,
        ..Backing::default()
    };
    let mut nodes = ["0"; 13];
    nodes[11] = "";
    assert!(matches!(
        construct(&account, &nodes, 12),
        Err(IntegerSourceError::Sequence(
            CollectionSourceError::Element { index: 11, .. }
        ))
    ));
    assert!(matches!(
        construct(&account, &["0"; 11], 11),
        Err(IntegerSourceError::Canonical(_))
    ));
}
