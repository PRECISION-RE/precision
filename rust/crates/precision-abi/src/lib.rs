//! Calling-convention labels, argument identities and checked value storage.
#![forbid(unsafe_code)]

mod convention;
mod position;
mod storage;

pub use convention::{
    CallingConventionName, CallingConventionNameKind, MAX_CALLING_CONVENTION_NAME_BYTES,
};
pub use position::{ParameterIndex, ReturnIndex};
pub use storage::{
    CheckedStorageError, RegisterSlice, ScopedValueStorage, StackLocation, StorageError,
    StorageLocation, StoragePiece, ValueStorage,
};
