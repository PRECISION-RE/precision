use thiserror::Error;

#[derive(Debug, Error)]
pub(crate) enum BuildMetadataError {
    #[error("the compiler target cannot be read")]
    Target(#[from] std::env::VarError),
    #[error("the compiler target is invalid")]
    Text(#[from] precision_bounded_text::TextValueError),
    #[error("the compiled provenance cannot be encoded")]
    Encoding(#[from] precision_project_format::RecordError),
    #[error("the compiled provenance encoding is not UTF-8")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("the compiled provenance cannot reach Cargo")]
    Output(#[from] std::io::Error),
}
