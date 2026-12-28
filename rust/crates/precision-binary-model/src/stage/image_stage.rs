use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Form in which the bytes of a binary are addressed.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(rename_all = "snake_case")]
#[wire(view = ImageStageView)]
#[wire_source(error = ImageStageSourceError, constructed, buffered_error = ImageStageBufferedSourceError)]
pub enum ImageStage {
    /// The bytes as stored in the file, addressed by file offset.
    FileImage,
    /// The bytes as mapped in memory once loaded, addressed by virtual address.
    RuntimeImage,
}

#[cfg(test)]
mod tests {
    use super::ImageStage;

    #[test]
    fn serialises_each_stage_under_its_snake_case_name() {
        assert_eq!(
            serde_json::to_string(&ImageStage::FileImage).unwrap(),
            "\"file_image\""
        );
        assert_eq!(
            serde_json::to_string(&ImageStage::RuntimeImage).unwrap(),
            "\"runtime_image\""
        );
    }
}
