mod buffered_consumption;
pub use buffered_consumption::BufferedConsumption;
mod owned_acquisition_check;
pub(in crate::source) use owned_acquisition_check::check_owned_source_locally;
mod owned_acquisition_delivery;
mod owned_acquisition_result;
mod owned_source;
pub use owned_acquisition_result::OwnedAcquisitionResult;
pub use owned_source::OwnedSource;
mod reference_source;
pub use reference_source::reference_source;
mod acquisition_failure;
mod acquisition_result;
mod buffered_source;
mod buffered_source_construction;
mod buffered_source_model;
mod model_adapter;
mod source_acquisition;
pub use buffered_source::BufferedSource;
pub(in crate::source) use source_acquisition::acquire_owned_source_with_context;
pub use source_acquisition::{acquire_owned_source, acquire_source};
pub(in crate::source) use source_acquisition::{acquire_source_in, acquire_source_locally};
pub(in crate::source) use source_acquisition::{
    acquire_source_in_reported_frame, local_acquisition_delivery_bytes,
    local_acquisition_reported_bytes,
};
mod collection_models;
mod scalar_models;
pub(in crate::source) use scalar_models::unsupported_integer;
mod source_contract;

pub use buffered_source_construction::BufferedSourceConstruction;
pub use buffered_source_model::BufferedSourceModel;
pub use model_adapter::Buffered;
pub use source_contract::SourceContract;
