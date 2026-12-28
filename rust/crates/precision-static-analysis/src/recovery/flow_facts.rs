use precision_decoder::ControlFlow;

use crate::NoReturnFunctions;

/// Effective function properties read by traversal and graph construction.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct FlowFacts<'a> {
    non_returning: Option<NoReturnFunctions<'a>>,
}

impl<'a> FlowFacts<'a> {
    pub(super) const fn new(non_returning: Option<NoReturnFunctions<'a>>) -> Self {
        Self { non_returning }
    }

    /// Continuation allowed by decoded flow and resolved direct-call return properties.
    pub(super) fn has_fallthrough(self, flow: ControlFlow) -> bool {
        flow.has_fallthrough()
            && !matches!(flow, ControlFlow::DirectCall(target)
                if self.non_returning.is_some_and(|known| known.contains(target)))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use precision_binary_model::VirtualAddress;

    use super::*;

    #[test]
    fn only_known_direct_calls_lose_their_decoded_continuation() {
        let target = VirtualAddress::new(0x1000);
        let known = BTreeSet::from([target]);
        let facts = FlowFacts::new(Some((&known).into()));
        assert!(!facts.has_fallthrough(ControlFlow::DirectCall(target)));
        assert!(facts.has_fallthrough(ControlFlow::DirectCall(VirtualAddress::new(0x2000))));
        for flow in [
            ControlFlow::Next,
            ControlFlow::ConditionalBranch(target),
            ControlFlow::IndirectCall(None),
            ControlFlow::Return,
            ControlFlow::DirectJump(target),
        ] {
            assert_eq!(facts.has_fallthrough(flow), flow.has_fallthrough());
        }
        assert!(FlowFacts::default().has_fallthrough(ControlFlow::DirectCall(target)));
    }
}
