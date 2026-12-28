use super::NativeQualificationError;
use precision_binary_model::{InputIdentity, StageMapping};

/// Exact canonical file/runtime interpretation shared by recipes and unmapped reads.
///
/// # Errors
/// Original canonical identity encoding refusal.
pub fn mapping_identity(mapping: &StageMapping) -> Result<InputIdentity, NativeQualificationError> {
    Ok(InputIdentity::of_content(
        &precision_project_format::encode_identity(mapping)?,
    ))
}
