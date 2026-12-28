use std::cell::Cell;
use std::ops::ControlFlow;

use precision_wire_model::{MemberVisitor, NodeVisitor, WireNode, WireObject, WireText, WireValue};

use super::probe::Probe;

/// Controlled second-emission failures at the actual immutable reservation boundary.
#[derive(Debug)]
pub(super) enum ReservationProducer {
    Growing(Cell<u32>),
    Shrinking(Cell<u32>),
    Cancelling(Cell<u32>),
    LateStop(Cell<u32>),
    Panicking(Cell<u32>),
}

impl WireValue for ReservationProducer {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        let (Self::Growing(emissions)
        | Self::Shrinking(emissions)
        | Self::Cancelling(emissions)
        | Self::LateStop(emissions)
        | Self::Panicking(emissions)) = self;
        let previous = emissions.get();
        emissions.set(previous + 1);
        match self {
            Self::Cancelling(_) if previous > 0 => ControlFlow::Break(()),
            Self::LateStop(_) if previous > 0 => {
                visitor(WireNode::Object(self))?;
                ControlFlow::Break(())
            }
            Self::Panicking(_) if previous > 0 => panic!("the reserved fill unwinds"),
            _ => visitor(WireNode::Object(self)),
        }
    }
}

impl WireObject for ReservationProducer {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        Probe { value: 1 }.visit_members(visitor)?;
        let extra = match self {
            Self::Growing(emissions) => emissions.get() > 1,
            Self::Shrinking(emissions) => emissions.get() == 1,
            Self::Cancelling(_) | Self::LateStop(_) | Self::Panicking(_) => false,
        };
        if extra {
            visitor(WireText::Utf8("extra"), WireNode::Unsigned(2))?;
        }
        ControlFlow::Continue(())
    }
}
