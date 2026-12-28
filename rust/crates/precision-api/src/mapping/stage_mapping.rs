use precision_binary_model::{ImageStage, StageAddress, StageRange};
use precision_contract::precision::location::v1 as wire;

/// Shared stage-qualified position and coverage projection.
pub(super) struct StageMapping;

impl StageMapping {
    pub(super) fn parse_address(
        stage: buffa::EnumValue<wire::ImageStage>,
        address: u64,
    ) -> Result<StageAddress, connectrpc::ConnectError> {
        use precision_binary_model::{FileOffset, VirtualAddress};
        match stage.as_known() {
            Some(wire::ImageStage::IMAGE_STAGE_FILE_IMAGE) => {
                Ok(StageAddress::FileImage(FileOffset::new(address)))
            }
            Some(wire::ImageStage::IMAGE_STAGE_RUNTIME_IMAGE) => {
                Ok(StageAddress::RuntimeImage(VirtualAddress::new(address)))
            }
            Some(wire::ImageStage::IMAGE_STAGE_UNSPECIFIED) | None => {
                Err(connectrpc::ConnectError::new(
                    connectrpc::ErrorCode::InvalidArgument,
                    "the image stage must be file image or runtime image",
                ))
            }
        }
    }

    pub(super) fn parse_range(
        range: &wire::StagedRange,
    ) -> Result<StageRange, connectrpc::ConnectError> {
        let start = Self::parse_address(range.start.stage, range.start.address)?;
        StageRange::new(start, range.length).map_err(|error| {
            connectrpc::ConnectError::new(
                connectrpc::ErrorCode::InvalidArgument,
                "the staged range is invalid",
            )
            .with_source(error)
        })
    }

    pub(super) const fn stage(stage: ImageStage) -> wire::ImageStage {
        match stage {
            ImageStage::FileImage => wire::ImageStage::IMAGE_STAGE_FILE_IMAGE,
            ImageStage::RuntimeImage => wire::ImageStage::IMAGE_STAGE_RUNTIME_IMAGE,
        }
    }

    pub(super) fn address(address: StageAddress) -> wire::StagedAddress {
        wire::StagedAddress {
            stage: Self::stage(address.stage()).into(),
            address: address.get(),
            ..wire::StagedAddress::default()
        }
    }

    pub(super) fn range(range: StageRange) -> wire::StagedRange {
        wire::StagedRange {
            start: Self::address(range.start()).into(),
            length: range.length(),
            ..wire::StagedRange::default()
        }
    }
}
