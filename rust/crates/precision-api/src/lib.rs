//! The Connect handlers of the daemon.
//!
//! The API validates every request at its entry with the rules the contract declares, before any domain value is
//! built, maps the request to a call of the operations and the result back to the wire with mappings that have no
//! wildcard arm, and maps each typed outcome of the operations to a Connect error code. The operations are
//! synchronous: a handler runs them on a thread of their own, so the connection that serves it stays free.
//!
//! The attribution of a change travels in the headers of the request, so every transport carries the same record.
//! The tasks of the long operations are kept by a runtime that needs no asynchronous runtime.

#![forbid(unsafe_code)]

mod api;
mod api_dispatcher;
mod attribution;
mod client;
pub mod constants;
mod errors;
mod maintenance;
mod mapping;
mod request_authority_error;
mod request_response_error;
mod request_response_offer;
mod request_response_state;
mod request_target;
mod response;
mod services;
mod switchable_dispatcher;
mod tasks;

pub use api::{Api, connect_service, connect_switchable_service};
pub use api_dispatcher::ApiDispatcher;
pub use attribution::AttributionHeaders;
pub use client::{CallFailure, RawCall, TaskTransport};
pub use errors::{ErrorCodes, RequestValidation};
pub use maintenance::{
    LiftSignal, MaintenanceApi, MaintenanceDispatcher, MaintenanceHandlers, MaintenanceState,
    ReadmissionFailure, ReadmissionFailureClass,
};
pub use mapping::{
    AnalysisMapping, AnnotationMapping, ClaimInputMapping, ClaimMapping, ConflictInputMapping,
    ConflictResolutionInputMapping, ElementMapping, PolicyInputMapping, PolicyMapping,
    ProjectMapping, ResolvedFactMapping, SourceControlMapping, StoreLifecycleMapping, TaskMapping,
    page_item_members, page_items_member, restate_refusals,
};
pub use precision_pass_host::Cancellation;
pub use request_target::RequestTarget;
pub use response::{BodylessRefusalService, RequestServiceError};
pub use services::{
    AnalysisHandlers, AnnotationHandlers, ApiState, NativeAnalysisHandlers, ProjectHandlers,
    QueryHandlers, StoreLifecycleHandlers, TaskAnswers, TaskHandlers, TaskOperation,
};
pub use switchable_dispatcher::SwitchableDispatcher;
pub use tasks::{TaskRuntime, TaskSnapshot, TaskStatus, TaskTimeError};
