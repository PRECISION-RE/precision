use precision_build_provenance::BuildIdentity;

use crate::error::ApplicationError;

pub(super) fn compiled_identity() -> Result<BuildIdentity, ApplicationError> {
    precision_project_format::decode_record(env!("PRECISION_COMPILED_BUILD_IDENTITY").as_bytes())
        .map_err(ApplicationError::BuildIdentityRecord)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiled_identity_is_immutable_for_the_process() {
        assert_eq!(compiled_identity().unwrap(), compiled_identity().unwrap());
    }
}
