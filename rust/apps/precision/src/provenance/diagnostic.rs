use clap::Command;
use precision_build_provenance::constants::BUILD_IDENTITY_COMMAND;
use precision_project_format::encode_record;

use super::compiled_identity::compiled_identity;
use crate::error::ApplicationError;
use crate::output;

pub(crate) fn definition() -> Command {
    Command::new(BUILD_IDENTITY_COMMAND).about("Return the immutable compiled build provenance")
}

pub(crate) fn write_identity() -> Result<(), ApplicationError> {
    let encoded =
        encode_record(&compiled_identity()?).map_err(ApplicationError::BuildIdentityEncoding)?;
    output::record(&encoded).map_err(ApplicationError::BuildIdentityOutput)
}
