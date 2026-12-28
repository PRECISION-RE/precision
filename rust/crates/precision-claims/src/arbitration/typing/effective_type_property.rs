use precision_binary_model::BitCount;
use precision_types::{TypeId, TypeShape};

use crate::{FactKey, ValueSupport};

/// A resolved graph property and its original claim support.
pub(in crate::arbitration) enum EffectiveTypeProperty<'a> {
    Shape {
        type_id: TypeId,
        fact: FactKey,
        support: &'a ValueSupport<TypeShape>,
    },
    Size {
        type_id: TypeId,
        fact: FactKey,
        support: &'a ValueSupport<BitCount>,
    },
}
