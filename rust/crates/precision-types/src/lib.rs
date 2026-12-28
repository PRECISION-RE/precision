//! Address-independent type identities and referenced semantic shapes.
#![forbid(unsafe_code)]

mod identity;
mod members;
mod names;
mod shape;

pub use identity::TYPE_ID_DIGEST_BYTES;
pub use identity::{
    TypeId, TypeIdParseError, TypeKey, TypeKeyKind, TypeNamespace, TypeNamespaceKind,
};
pub use members::{FieldIndex, FieldPresence, FieldProperty};
pub use names::{FieldName, FieldNameKind, TypeName, TypeNameKind};
pub use shape::{ArrayExtent, PrimitiveEncoding, Qualifier, RecordKind, ReferenceKind, TypeShape};

pub use shape::ParameterListKind;

mod comparison;
pub use comparison::{
    CheckedIntegerTypeError, IntegerRangeViolation, IntegerRangeViolationView, IntegerTypeCheck,
    IntegerTypeCheckView, ScopedIntegerTypeCheck,
};
pub use comparison::{
    CheckedTypeError, ScopedTypeComparison, TypeComparison, TypeComparisonView, TypeDefinition,
    TypeMismatch, TypeMismatchView, TypeRelation, TypeRelationView,
};

mod values;
pub use values::{
    CheckedIntegerError, IntegerSourceError, IntegerValue, IntegerValueParseError,
    ScopedIntegerValue, validate_canonical_signed_bytes,
};
