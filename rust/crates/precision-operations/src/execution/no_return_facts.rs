//! The `NoReturn` functions one analysis consumes, as one value with the witness that names them.
//!
//! The recursive analysis and the native qualification both read this value, so the set they act on and the witness
//! of that set cannot disagree.
//! The cached report depends on no other snapshot-derived input: its cache key takes the witness of this value.

use std::collections::BTreeSet;

use precision_binary_model::{InputIdentity, InputIdentityHasher, VirtualAddress};

/// Domain tag of the witness of a `NoReturn` set; a change of the encoding changes the tag.
const WITNESS_DOMAIN: &[u8] = b"precision.no-return-facts.v1";

/// `NoReturn` functions of one analyzed input, with the witness of the set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NoReturnFacts {
    functions: BTreeSet<VirtualAddress>,
    witness: InputIdentity,
}

impl NoReturnFacts {
    /// The facts of `functions`, with the witness of that exact set.
    pub(crate) fn of(functions: BTreeSet<VirtualAddress>) -> Self {
        let witness = witness_of(&functions);
        Self { functions, witness }
    }

    /// The `NoReturn` functions, in address order.
    pub(crate) const fn functions(&self) -> &BTreeSet<VirtualAddress> {
        &self.functions
    }

    /// The witness of the set: equal for equal sets, and different for every other set.
    pub(crate) const fn witness(&self) -> InputIdentity {
        self.witness
    }
}

/// SHA-256 over the domain tag, the count of the set, then every address of the set in order, each as eight
/// big-endian bytes.
fn witness_of(functions: &BTreeSet<VirtualAddress>) -> InputIdentity {
    let mut hasher = InputIdentityHasher::new();
    hasher.update(WITNESS_DOMAIN);
    hasher.update(
        &u64::try_from(functions.len())
            .unwrap_or(u64::MAX)
            .to_be_bytes(),
    );
    for function in functions {
        hasher.update(&function.get().to_be_bytes());
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(addresses: &[u64]) -> BTreeSet<VirtualAddress> {
        addresses
            .iter()
            .map(|address| VirtualAddress::new(*address))
            .collect()
    }

    #[test]
    fn equal_sets_have_equal_witnesses_and_a_changed_set_has_another() {
        let facts = NoReturnFacts::of(set(&[0x10, 0x20]));
        assert_eq!(
            facts.witness(),
            NoReturnFacts::of(set(&[0x20, 0x10])).witness()
        );
        assert_ne!(facts.witness(), NoReturnFacts::of(set(&[0x10])).witness());
        assert_ne!(
            facts.witness(),
            NoReturnFacts::of(set(&[0x10, 0x30])).witness()
        );
        assert_ne!(
            facts.witness(),
            NoReturnFacts::of(BTreeSet::new()).witness()
        );
    }

    #[test]
    fn the_set_is_kept_in_address_order() {
        let facts = NoReturnFacts::of(set(&[0x30, 0x10]));
        let ordered: Vec<u64> = facts
            .functions()
            .iter()
            .map(|address| address.get())
            .collect();
        assert_eq!(ordered, [0x10, 0x30]);
    }
}
