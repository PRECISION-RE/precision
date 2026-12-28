use super::family_name::FamilyGeneration;
use super::layout_directory_error::LayoutDirectoryError;

/// Prefix of the baseline loss keys in the journal state table; the namespace's derived key follows it.
const BASELINE_LOSS_PREFIX: &[u8] = b"baseline-unavailable/";

/// Version byte of a baseline loss record.
const RECORD_VERSION: u8 = 1;

/// Stored byte of a baseline lost with a sealed family.
const FAMILY_SEALED_BYTE: u8 = 1;

/// Stored byte of a baseline lost with the derived representation a store layout lift discarded.
const STORE_LAYOUT_LIFT_BYTE: u8 = 2;

/// Stored byte of a baseline lost with a fenced namespace.
const NAMESPACE_FENCED_BYTE: u8 = 3;

/// Bytes of an encoded generation inside a record.
const GENERATION_BYTES: usize = 8;

/// Why the trusted confirmed baseline of a namespace is no longer available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BaselineLossCause {
    /// The family that held the namespace was sealed and its route withdrawn.
    FamilySealed(FamilyGeneration),
    /// The rows of the namespace in this family were fenced and its route withdrawn.
    NamespaceFenced(FamilyGeneration),
    /// The derived representation of the store was discarded by the operator's store layout lift.
    StoreLayoutLift,
}

/// The record that a namespace has no trusted confirmed baseline.
///
/// The record stays until an attributed confirmation establishes a new baseline: while it exists, a publication of
/// the namespace is retained as a candidate outside current support and is never taken for the baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BaselineLoss {
    cause: BaselineLossCause,
}

impl BaselineLoss {
    /// The record of a baseline lost for `cause`.
    pub(crate) const fn of(cause: BaselineLossCause) -> Self {
        Self { cause }
    }

    /// The prefix every baseline loss key starts with: scanning it lists every namespace without a baseline.
    pub(crate) const PREFIX: &'static [u8] = BASELINE_LOSS_PREFIX;

    /// The state key of the record of the namespace whose derived key is `namespace_key`.
    pub(crate) fn key(namespace_key: &[u8]) -> Vec<u8> {
        BASELINE_LOSS_PREFIX
            .iter()
            .copied()
            .chain(namespace_key.iter().copied())
            .collect()
    }

    /// The exact stored bytes of this record: the version, the cause, then the generation (zero when none applies).
    pub(crate) fn encode(self) -> [u8; 2 + GENERATION_BYTES] {
        let (cause, generation) = match self.cause {
            BaselineLossCause::FamilySealed(generation) => (FAMILY_SEALED_BYTE, generation.get()),
            BaselineLossCause::NamespaceFenced(generation) => {
                (NAMESPACE_FENCED_BYTE, generation.get())
            }
            BaselineLossCause::StoreLayoutLift => (STORE_LAYOUT_LIFT_BYTE, 0),
        };
        let mut bytes = [0; 2 + GENERATION_BYTES];
        bytes[0] = RECORD_VERSION;
        bytes[1] = cause;
        bytes[2..].copy_from_slice(&generation.to_be_bytes());
        bytes
    }

    /// The record stored as `bytes`, with a distinct typed refusal for each failure.
    ///
    /// # Errors
    ///
    /// [`LayoutDirectoryError::Empty`] for an empty record, [`LayoutDirectoryError::UnknownVersion`] for another
    /// version, and [`LayoutDirectoryError::Integrity`] for a wrong length, an unknown cause, a sealed-family cause
    /// without a generation or a lift cause with one.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, LayoutDirectoryError> {
        let integrity = LayoutDirectoryError::Integrity {
            version: RECORD_VERSION,
        };
        let Some((&version, body)) = bytes.split_first() else {
            return Err(LayoutDirectoryError::Empty);
        };
        if version != RECORD_VERSION {
            return Err(LayoutDirectoryError::UnknownVersion { version });
        }
        let Some((&cause, generation)) = body.split_first() else {
            return Err(integrity);
        };
        let generation = <[u8; GENERATION_BYTES]>::try_from(generation)
            .map(u64::from_be_bytes)
            .map_err(|_| integrity)?;
        let cause = match (cause, std::num::NonZeroU64::new(generation)) {
            (FAMILY_SEALED_BYTE, Some(generation)) => {
                BaselineLossCause::FamilySealed(FamilyGeneration::new(generation))
            }
            (NAMESPACE_FENCED_BYTE, Some(generation)) => {
                BaselineLossCause::NamespaceFenced(FamilyGeneration::new(generation))
            }
            (STORE_LAYOUT_LIFT_BYTE, None) => BaselineLossCause::StoreLayoutLift,
            _ => return Err(integrity),
        };
        Ok(Self { cause })
    }
}

#[cfg(test)]
mod tests {
    use super::{BaselineLoss, BaselineLossCause, LayoutDirectoryError};
    use crate::schema::FamilyGeneration;
    use std::num::NonZeroU64;

    fn sealed(generation: u64) -> BaselineLoss {
        BaselineLoss::of(BaselineLossCause::FamilySealed(FamilyGeneration::new(
            NonZeroU64::new(generation).unwrap(),
        )))
    }

    #[test]
    fn each_cause_is_pinned_to_its_bytes_and_round_trips() {
        let mut expected = vec![1, 1];
        expected.extend_from_slice(&3u64.to_be_bytes());
        assert_eq!(sealed(3).encode().to_vec(), expected);
        let lift = BaselineLoss::of(BaselineLossCause::StoreLayoutLift);
        let mut expected = vec![1, 2];
        expected.extend_from_slice(&0u64.to_be_bytes());
        assert_eq!(lift.encode().to_vec(), expected);
        let fenced = BaselineLoss::of(BaselineLossCause::NamespaceFenced(FamilyGeneration::new(
            NonZeroU64::new(4).unwrap(),
        )));
        let mut expected = vec![1, 3];
        expected.extend_from_slice(&4u64.to_be_bytes());
        assert_eq!(fenced.encode().to_vec(), expected);
        for loss in [sealed(3), lift, fenced] {
            assert_eq!(BaselineLoss::decode(&loss.encode()), Ok(loss));
        }
    }

    #[test]
    fn the_key_is_the_prefix_followed_by_the_namespace_key() {
        assert_eq!(
            BaselineLoss::key(b"ns"),
            b"baseline-unavailable/ns".to_vec()
        );
        assert!(BaselineLoss::key(b"ns").starts_with(BaselineLoss::PREFIX));
    }

    #[test]
    fn a_record_that_does_not_validate_is_refused_with_its_cause() {
        let integrity = Err(LayoutDirectoryError::Integrity { version: 1 });
        assert_eq!(BaselineLoss::decode(&[]), Err(LayoutDirectoryError::Empty));
        let mut unknown_version = sealed(1).encode();
        unknown_version[0] = 9;
        assert_eq!(
            BaselineLoss::decode(&unknown_version),
            Err(LayoutDirectoryError::UnknownVersion { version: 9 })
        );
        assert_eq!(BaselineLoss::decode(&sealed(1).encode()[..9]), integrity);
        let mut unknown_cause = sealed(1).encode();
        unknown_cause[1] = 7;
        assert_eq!(BaselineLoss::decode(&unknown_cause), integrity);
        let mut sealed_without_generation = sealed(1).encode();
        sealed_without_generation[2..].copy_from_slice(&0u64.to_be_bytes());
        assert_eq!(BaselineLoss::decode(&sealed_without_generation), integrity);
        let mut lift_with_generation =
            BaselineLoss::of(BaselineLossCause::StoreLayoutLift).encode();
        lift_with_generation[2..].copy_from_slice(&1u64.to_be_bytes());
        assert_eq!(BaselineLoss::decode(&lift_with_generation), integrity);
    }
}
