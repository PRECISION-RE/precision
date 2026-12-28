use super::constants::VALIDATOR_FILE_SUFFIX;
use super::output_names::VALIDATORS_DIRECTORY;

/// The Rust text that includes each validator file in a module of its own, beside the wire types of its package.
///
/// A validator file is named after its package, `precision.analysis.v1.validate.rs` for `precision.analysis.v1`.
/// Module imports expose local wire names and qualified package paths.
/// Included paths are relative to the file containing the modules.
pub(crate) fn validator_modules(file_names: &[String]) -> String {
    file_names
        .iter()
        .filter_map(|name| {
            let package = name.strip_suffix(VALIDATOR_FILE_SUFFIX)?;
            let module = package.replace('.', "_");
            let path = package.replace('.', "::");
            Some(format!(
                "pub mod {module} {{
    use crate::*;
    use crate::{path}::*;
    include!(\"{VALIDATORS_DIRECTORY}/{name}\");
}}
"
            ))
        })
        .collect()
}
