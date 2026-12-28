use crate::ScratchRefusal;
use crate::traversal::protocol_slot::ProtocolSlot;
use crate::traversal::root_scope::Located;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScratchGrant;
    use crate::source::test_support::LimitedScratchAccount;
    use std::cell::Cell;
    use std::ops::ControlFlow;

    #[test]
    fn exact_slot_residency_precedes_construction_and_releases_its_original_account() {
        type Slot<'scope> = ProtocolSlot<[u8; 31], ScratchGrant<'scope>>;
        let bytes = size_of::<Slot<'_>>() as u64;
        let refused = LimitedScratchAccount::new(bytes - 1);
        let context = crate::SourceContext::charged(&refused);
        let constructed = Cell::new(false);
        let outcome = Slot::new_checked(&|bytes| context.reserve(1, bytes), || {
            constructed.set(true);
            [7; 31]
        });
        assert!(matches!(
            outcome,
            Err(Located {
                cause: crate::ProjectionError::Scratch(ScratchRefusal),
                ..
            })
        ));
        assert!(!constructed.get());
        assert_eq!(refused.retained(), 0);

        let account = LimitedScratchAccount::new(bytes);
        let context = crate::SourceContext::charged(&account);
        let ControlFlow::Continue(slot) =
            Slot::new_checked(&|bytes| context.reserve(1, bytes), || [7; 31]).unwrap()
        else {
            panic!("unexpected stop")
        };
        assert_eq!(slot.value, [7; 31]);
        assert_eq!(account.retained(), bytes);
        drop(slot);
        assert_eq!(account.retained(), 0);
    }
}
