//! The API of a daemon that holds a store this build refuses.
//!
//! No project can be opened over a store whose derived representation the build refuses, so no project operation can
//! be served. The process still holds the store, and an operator still needs to learn why it is refused and to lift
//! the refusal. This module serves exactly that: the store lifecycle operations over the held store, and for every
//! other operation of the contract the typed refusal. Once the lift succeeded the holder opens the project over
//! another owner of the store, so no other process can take the store in between, and releases its own owner only
//! when the project opened.

mod maintenance_api;
mod maintenance_dispatcher;
mod maintenance_handlers;
mod maintenance_state;
mod readmission_failure;

pub use maintenance_api::{LiftSignal, MaintenanceApi};
pub use maintenance_dispatcher::MaintenanceDispatcher;
pub use maintenance_handlers::MaintenanceHandlers;
pub use maintenance_state::MaintenanceState;
pub use readmission_failure::{ReadmissionFailure, ReadmissionFailureClass};
