use precision_disassembly::SectionCodeError;
use precision_loader::LoadError;
use thiserror::Error;

#[derive(Debug, Error)]
pub(crate) enum SetupError {
    #[error("benchmark image does not load: {0}")]
    Load(#[from] LoadError),
    #[error("benchmark code section unavailable: {0}")]
    Code(#[from] SectionCodeError),
}
