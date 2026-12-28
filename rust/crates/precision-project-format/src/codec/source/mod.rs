mod buffered;
pub(in crate::codec) use buffered::BUFFERED_RECURSION_LIMIT;
mod error;
mod grammar;
mod model_flow;
mod source_text;
pub(in crate::codec) use model_flow::ModelFlow;
mod source_flow;
pub(in crate::codec) use source_flow::SourceFlow;

pub use error::SourceTextError;
pub use source_text::SourceText;

pub(in crate::codec) use grammar::visit_source_reporting;
pub use grammar::{
    CheckedSourceEvent, Expectation, SourceEvent, SourceKind, SourceMode, visit_checked_source,
    visit_source,
};

mod charged_pass;
pub(in crate::codec) use charged_pass::ChargedPass;
mod checked_checkpoint_stop;
mod checked_event_visitor;
mod checked_number_source;
mod checked_replay;
mod checked_source_checkpoint;
mod checked_source_text;
mod source_consumer;
pub(in crate::codec) use checked_source_text::{
    accepts_checked_text_spelling, checked_name_index, checked_text_spelling_workspace_bytes,
    checked_text_validation_workspace_bytes,
};
mod claim_text_paths;
pub(in crate::codec) use claim_text_paths::ClaimTextPaths;
mod replay_event;
mod replay_string;
mod replay_token;
mod source_children;
mod source_cursor;
mod source_document;
mod source_elements;
mod source_members;
mod source_traversal;
pub(in crate::codec) use replay_token::ObservedCheckedString;
pub(in crate::codec) use source_document::ProvedTextReplay;
pub(in crate::codec) use source_document::ScannedSourceSpan;
pub use source_document::SourceDocument;

mod source_pass_context;
pub(in crate::codec) use source_pass_context::SourcePassContext;
mod source_projection_callback;
mod source_replay;
