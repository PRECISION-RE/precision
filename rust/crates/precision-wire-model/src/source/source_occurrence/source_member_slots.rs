use super::{SourceOccurrence, SourcePosition, SourceReplayToken};
use crate::{SourceObject, SourceReplayError};

/// A fixed set of member occurrences with one shared replay owner.
///
/// The slots keep only positions supplied by this live object. An absent
/// member is distinct from every provider-defined position, including zero.
#[derive(Debug)]
pub struct SourceMemberSlots<'source, const N: usize> {
    object: &'source SourceObject<'source>,
    positions: [Option<SourcePosition>; N],
}

impl<'source, const N: usize> SourceMemberSlots<'source, N> {
    /// Start with all slots empty in the given object scope.
    #[must_use]
    pub const fn new(object: &'source SourceObject<'source>) -> Self {
        Self {
            object,
            positions: [None; N],
        }
    }

    /// One setter per slot, in declaration order. A foreign occurrence is
    /// rejected before changing the previously recorded position.
    pub fn writers(
        &mut self,
    ) -> impl Iterator<Item = impl FnOnce(SourceOccurrence<'source>) -> Result<(), SourceReplayError>>
    {
        let object = self.object;
        self.positions.iter_mut().map(move |slot| {
            move |occurrence: SourceOccurrence<'source>| {
                let position = occurrence.position();
                if !SourceReplayToken::new(occurrence.provider, position).is_for(object) {
                    return Err(SourceReplayError::ForeignOwner { position });
                }
                *slot = Some(position);
                Ok(())
            }
        })
    }

    /// Replayable occurrences in declaration order, including empty slots.
    pub fn members(&self) -> impl Iterator<Item = Option<SourceOccurrence<'source>>> {
        self.positions
            .iter()
            .map(|slot| slot.map(|position| SourceOccurrence::at(self.object, position)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        SourceNode, SourceObjectProvider, SourceProvider, SourceValue, SourceVisitor, WireText,
    };
    use std::ops::ControlFlow;

    #[derive(Debug)]
    struct Provider;

    impl SourceProvider for Provider {
        fn visit_source_position(
            &self,
            position: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            assert_eq!(position, SourcePosition::new(0));
            visitor(SourceNode::Number("7"))
        }
    }

    impl SourceObjectProvider for Provider {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(WireText::Utf8("bound"), SourcePosition::new(0))
        }
    }

    #[test]
    fn only_the_original_object_may_fill_a_slot_even_with_the_same_provider() {
        let original = SourceObject::new(&Provider);
        let other = SourceObject::new(&Provider);
        let mut slots = SourceMemberSlots::<2>::new(&original);
        for (object, expected) in [
            (&original, Ok(())),
            (
                &other,
                Err(SourceReplayError::ForeignOwner {
                    position: SourcePosition::new(0),
                }),
            ),
        ] {
            let mut observed = None;
            let result = object.visit_member_occurrences(&mut |_, member| {
                observed = Some(slots.writers().nth(1).unwrap()(member));
                ControlFlow::Continue(())
            });
            assert_eq!(result, ControlFlow::Continue(()));
            assert_eq!(observed, Some(expected));
        }
        let mut members = slots.members();
        assert!(members.next().unwrap().is_none());
        let member = members.next().unwrap().unwrap();
        assert!(members.next().is_none());
        let mut calls = 0;
        let result = member.visit_source_root(&mut |node| {
            assert!(matches!(node, SourceNode::Number("7")));
            calls += 1;
            ControlFlow::Continue(())
        });
        assert_eq!(result, ControlFlow::Continue(()));
        assert_eq!(calls, 1);
    }
}
