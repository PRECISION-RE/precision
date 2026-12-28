//! Fixtures of the tests of the surfaces.
//!
//! A project directory holds a git repository whose local configuration turns signing off, since the workstation
//! signs every commit through its global configuration. A small PE32 image gives the operations something to load
//! without external inputs. Attribution records give the clients of the tests a face.
//! A COFF object builder writes the original object files that the COFF tests read.
//!
//! A fixture that cannot be set up fails the test that asked for it, so the functions here panic instead of
//! returning errors.

#![forbid(unsafe_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::missing_panics_doc,
    reason = "test support: a fixture that cannot be set up fails the test that asked for it"
)]

/// Root of the Windows test files built from the C++ fixtures.
pub const GENERATED_WINDOWS_CORPUS_ROOT_VARIABLE: &str = "GENERATED_WINDOWS_CORPUS_ROOT";

mod analysis_semantics;
mod attribution_records;
mod call_graph_expectation;
mod code_and_data_image;
mod coff_object;
mod decoding;
mod execution;
mod import_thunk_image;
#[cfg(feature = "legacy-contract")]
pub mod legacy_contract;
mod msvc;
mod project_directory;
mod record_units;
mod registry;
mod small_image;
mod storage;
mod switch_image;
mod wire;

pub use analysis_semantics::{
    NATIVE_SEMANTICS_RECEIPT_PREFIX, NativeSemanticsFixture, NativeSemanticsReceipt,
};
pub use attribution_records::{human, llm};
pub use call_graph_expectation::assert_small_call_graph;
pub use code_and_data_image::{DATA_ADDRESS, code_and_data_image, referenced_wide_strings_image};
pub use coff_object::{
    DATA_CHARACTERISTICS, DEBUG_CHARACTERISTICS, FixtureRelocation, FixtureSection,
    FixtureSectionName, FixtureSymbol, TEXT_CHARACTERISTICS, object, object_with_addresses, pad_to,
    short_import_object,
};
pub use decoding::{CountingIcedDecoder, ObservedDecoder};
pub use execution::{checked_pass_context, checked_pass_context_with_deadline};
pub use import_thunk_image::import_thunk_image;
pub use msvc::{
    msvc_exceptions_image, msvc_object_tables_image, msvc_rtti_image, msvc_seh4_helper_image,
    msvc_seh4_image, msvc_throw_info_image,
};
pub use project_directory::ProjectDirectory;
pub use record_units::largest_identity_encoding;
pub use registry::{OPERATION_REQUIREMENTS, OperationRequirement, RegistrySource};
pub use small_image::{
    SMALL_IMAGE_CODE, SMALL_IMAGE_CODE_FILE_OFFSET, SMALL_IMAGE_RAW_SECTION_BYTES,
    SMALL_IMAGE_TEXT_ADDRESS, repeated_code_image, small_image, small_image_with_code,
};
pub use storage::{all_table_rows, read_table_rows};
pub use switch_image::switch_image;
pub use wire::model_projection;
pub use wire::{
    RequestScratchAccount, ResumeCallback, SourceScratchAccount, finite_json, survives,
};
