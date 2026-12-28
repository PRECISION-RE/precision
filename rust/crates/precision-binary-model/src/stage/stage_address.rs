use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::image_stage::ImageStage;
use crate::address::{FileOffset, VirtualAddress};

/// Address naming the image stage it belongs to.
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
#[serde(tag = "stage", content = "address", rename_all = "snake_case")]
#[wire(view = StageAddressView)]
#[wire_source(error = StageAddressSourceError, constructed, buffered_error = StageAddressBufferedSourceError)]
pub enum StageAddress {
    /// Offset in the file image.
    FileImage(FileOffset),
    /// Virtual address in the runtime image.
    RuntimeImage(VirtualAddress),
}

impl StageAddress {
    /// Numeric position within this address's image stage.
    #[must_use]
    pub const fn get(self) -> u64 {
        match self {
            Self::FileImage(offset) => offset.get(),
            Self::RuntimeImage(address) => address.get(),
        }
    }

    /// Stage the address belongs to.
    #[must_use]
    pub const fn stage(&self) -> ImageStage {
        match self {
            Self::FileImage(_) => ImageStage::FileImage,
            Self::RuntimeImage(_) => ImageStage::RuntimeImage,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StageAddress;
    use crate::address::{FileOffset, VirtualAddress};
    use crate::stage::ImageStage;

    #[test]
    fn numeric_positions_do_not_change_the_address_space_identity() {
        let file = StageAddress::FileImage(FileOffset::new(4096));
        let runtime = StageAddress::RuntimeImage(VirtualAddress::new(4096));
        assert_eq!(file.get(), 4096);
        assert_eq!(runtime.get(), 4096);
        assert_ne!(file, runtime);
    }

    #[test]
    fn each_variant_reports_its_own_stage() {
        assert_eq!(
            StageAddress::FileImage(FileOffset::new(1)).stage(),
            ImageStage::FileImage
        );
        assert_eq!(
            StageAddress::RuntimeImage(VirtualAddress::new(1)).stage(),
            ImageStage::RuntimeImage
        );
    }

    #[test]
    fn serialises_the_stage_beside_the_decimal_address() {
        let json =
            serde_json::to_string(&StageAddress::RuntimeImage(VirtualAddress::new(4096))).unwrap();
        assert_eq!(json, r#"{"stage":"runtime_image","address":"4096"}"#);
    }

    #[test]
    fn deserialises_what_it_serialised() {
        let original = StageAddress::FileImage(FileOffset::new(1024));
        let json = serde_json::to_string(&original).unwrap();
        assert_eq!(
            serde_json::from_str::<StageAddress>(&json).unwrap(),
            original
        );
    }

    #[test]
    fn wire_view_keeps_actual_stage_and_decimal_payload_at_all_boundaries() {
        use precision_wire_model::{WireNode, WireText, project};
        use std::ops::ControlFlow;

        for value in [0, 1, 9_007_199_254_740_992, u64::MAX] {
            for fixture in [
                StageAddress::FileImage(FileOffset::new(value)),
                StageAddress::RuntimeImage(VirtualAddress::new(value)),
            ] {
                let expected = serde_json::to_value(fixture).unwrap();
                for _ in 0..2 {
                    let projected = project(&fixture, &mut |node| {
                        let WireNode::Object(object) = node else {
                            panic!("stage address is an adjacent object")
                        };
                        let mut members = serde_json::Map::new();
                        assert_eq!(
                            object.visit_members(&mut |name, node| {
                                let WireText::Utf8(name) = name else {
                                    panic!("declared field name is UTF-8")
                                };
                                let text = match node {
                                    WireNode::Text(WireText::Utf8(text)) => text.to_owned(),
                                    WireNode::Text(WireText::Characters(characters)) => {
                                        match &fixture {
                                            StageAddress::FileImage(offset) => {
                                                assert!(std::ptr::addr_eq(characters, offset));
                                            }
                                            StageAddress::RuntimeImage(address) => {
                                                assert!(std::ptr::addr_eq(characters, address));
                                            }
                                        }
                                        let mut text = String::new();
                                        assert_eq!(
                                            characters.visit_characters(&mut |character| {
                                                text.push(character);
                                                ControlFlow::Continue(())
                                            }),
                                            ControlFlow::Continue(())
                                        );
                                        assert_eq!(text.len(), characters.utf8_len());
                                        text
                                    }
                                    _ => panic!("stage address fields are strings"),
                                };
                                assert!(
                                    members
                                        .insert(name.to_owned(), serde_json::Value::String(text))
                                        .is_none()
                                );
                                ControlFlow::Continue(())
                            }),
                            ControlFlow::Continue(())
                        );
                        assert_eq!(serde_json::Value::Object(members), expected);
                        let mut visits = 0;
                        assert_eq!(
                            object.visit_members(&mut |_, _| {
                                visits += 1;
                                ControlFlow::Break(())
                            }),
                            ControlFlow::Break(())
                        );
                        assert_eq!(visits, 1);
                        ControlFlow::Continue(())
                    });
                    assert!(matches!(
                        projected,
                        Ok(precision_wire_model::Projection::Completed)
                    ));
                }
            }
        }
    }
}
