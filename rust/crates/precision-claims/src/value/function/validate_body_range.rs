use precision_binary_model::{ImageStage, StageRange};

use super::FunctionBodyError;

pub(super) fn validate_body_range(
    range: StageRange,
    stage: ImageStage,
) -> Result<(), FunctionBodyError> {
    if range.length() == 0 {
        return Err(FunctionBodyError::EmptyRange {
            start: range.start(),
        });
    }
    if range.stage() != stage {
        return Err(FunctionBodyError::MixedStages {
            expected: stage,
            actual: range.stage(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{FileOffset, StageAddress, VirtualAddress};

    use super::*;

    #[test]
    fn empty_ranges_precede_stage_mismatch_and_valid_ranges_keep_their_stage() {
        let file = StageAddress::FileImage(FileOffset::new(16));
        let empty = StageRange::new(file, 0).unwrap();
        assert_eq!(
            validate_body_range(empty, ImageStage::RuntimeImage),
            Err(FunctionBodyError::EmptyRange { start: file })
        );
        let nonempty = StageRange::new(file, 1).unwrap();
        assert_eq!(
            validate_body_range(nonempty, ImageStage::RuntimeImage),
            Err(FunctionBodyError::MixedStages {
                expected: ImageStage::RuntimeImage,
                actual: ImageStage::FileImage,
            })
        );
        assert_eq!(validate_body_range(nonempty, ImageStage::FileImage), Ok(()));
        let runtime =
            StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(32)), 1).unwrap();
        assert_eq!(
            validate_body_range(runtime, ImageStage::RuntimeImage),
            Ok(())
        );
    }
}
