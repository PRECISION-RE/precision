mod comment_text;
mod constants;
mod convention;
mod fact_value;
pub use convention::{ConventionAssertion, ConventionAssertionView};
mod function;
mod name_role;
mod reference;
mod return_behavior;
mod set;
mod switch;
mod symbol_name;

pub use comment_text::{CommentKind, CommentText};
pub use fact_value::FactValue;
pub use name_role::NameRole;
pub use return_behavior::ReturnBehavior;
pub use symbol_name::{SymbolName, SymbolNameKind};

pub use function::{FunctionBody, FunctionBodyError};
pub(crate) use function::{ScopedFunctionBody, ScopedFunctionBodyError, validate_entry_coverage};

pub use set::{Membership, SetAssertion, SetExtent};

pub(crate) use set::MembershipEvidence;

pub use reference::{CrossReference, CrossReferenceKind, ReferenceAssertion};

pub use switch::{SwitchEntryEncoding, SwitchLayout, SwitchLayoutError};

mod types;
pub(crate) use convention::{ConventionAssertionBorrowed, ConventionAssertionScope};
pub(crate) use types::DataTypeAssertionBorrowed;
pub(crate) use types::DataTypeAssertionScope;
pub use types::{DataTypeAssertion, DataTypeAssertionView, PrototypeAssertion};
