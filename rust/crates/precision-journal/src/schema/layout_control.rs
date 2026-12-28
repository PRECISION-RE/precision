use super::layout_control_error::LayoutControlError;
use super::layout_control_state::LayoutControlState;
use super::layout_control_tag::LayoutControlTag;

/// Key of the store layout control in the journal state table. Disjoint from every other state key and from every
/// name the derived purge removes, so no earlier writer ever wrote it.
pub(crate) const LAYOUT_CONTROL_KEY: &[u8] = b"layout-control";

/// Number of bytes of the encoded control: its tag, then its state.
const ENCODED_CONTROL_BYTES: usize = 2;

/// The outer authority of a store in the family layout: its representation tag and initialization state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LayoutControl {
    tag: LayoutControlTag,
    state: LayoutControlState,
}

impl LayoutControl {
    /// A control of the given representation and state.
    pub(crate) const fn new(tag: LayoutControlTag, state: LayoutControlState) -> Self {
        Self { tag, state }
    }

    /// The exact stored bytes of this control: its tag byte, then its state byte.
    pub(crate) const fn encode(self) -> [u8; ENCODED_CONTROL_BYTES] {
        [self.tag.byte(), self.state.byte()]
    }

    /// The control stored as `bytes`, with a distinct typed refusal for each failure.
    ///
    /// # Errors
    ///
    /// [`LayoutControlError::Empty`] for no bytes, [`LayoutControlError::UnknownTag`] for a tag this build does
    /// not read, and [`LayoutControlError::Integrity`] for any other length or state that does not validate.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, LayoutControlError> {
        let Some(&tag_byte) = bytes.first() else {
            return Err(LayoutControlError::Empty);
        };
        let Some(tag) = LayoutControlTag::from_byte(tag_byte) else {
            return Err(LayoutControlError::UnknownTag { tag: tag_byte });
        };
        let state = match bytes {
            [_, state_byte] => LayoutControlState::from_byte(*state_byte),
            _ => None,
        };
        match state {
            Some(state) => Ok(Self::new(tag, state)),
            None => Err(LayoutControlError::Integrity { tag: tag_byte }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LayoutControl, LayoutControlError, LayoutControlState, LayoutControlTag};

    #[test]
    fn the_encoding_of_each_tag_and_state_is_pinned() {
        assert_eq!(
            LayoutControl::new(
                LayoutControlTag::FamilyLayoutImmutableNamespaceEditions,
                LayoutControlState::Initialized
            )
            .encode(),
            [3, 1]
        );
        assert_eq!(
            LayoutControl::new(
                LayoutControlTag::FamilyLayoutImmutableNamespaceEditions,
                LayoutControlState::PendingMaterialization
            )
            .encode(),
            [3, 2]
        );
    }

    #[test]
    fn an_encoded_control_decodes_to_itself() {
        let control = LayoutControl::new(
            LayoutControlTag::FamilyLayoutImmutableNamespaceEditions,
            LayoutControlState::PendingMaterialization,
        );
        assert_eq!(LayoutControl::decode(&control.encode()), Ok(control));
    }

    #[test]
    fn an_unknown_tag_is_refused_apart_from_an_integrity_failure() {
        assert_eq!(
            LayoutControl::decode(&[9, 1]),
            Err(LayoutControlError::UnknownTag { tag: 9 })
        );
        assert_eq!(
            LayoutControl::decode(&[3, 9]),
            Err(LayoutControlError::Integrity { tag: 3 })
        );
        assert_eq!(
            LayoutControl::decode(&[3, 1, 0]),
            Err(LayoutControlError::Integrity { tag: 3 })
        );
        assert_eq!(LayoutControl::decode(&[]), Err(LayoutControlError::Empty));
    }

    #[test]
    fn every_retired_tag_is_unknown_before_state_or_length_validation() {
        for tag in [1, 2] {
            for bytes in [vec![tag], vec![tag, 1], vec![tag, 9, 0]] {
                assert_eq!(
                    LayoutControl::decode(&bytes),
                    Err(LayoutControlError::UnknownTag { tag })
                );
            }
        }
    }
}
