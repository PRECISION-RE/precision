use crate::facts::Element;
use precision_binary_model::{ImageStage, InputIdentity};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Byte identity and address space to which a source binds its address-dependent assertion.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    bon::Builder,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = ImageAnchorView)]
#[wire_source(error = ImageAnchorSourceError, constructed, buffered_error = ImageAnchorBufferedSourceError)]
pub struct ImageAnchor {
    input: InputIdentity,
    stage: ImageStage,
}

impl ImageAnchor {
    /// Byte identity asserted by the source.
    #[must_use]
    pub const fn input(self) -> InputIdentity {
        self.input
    }

    /// Address space asserted by the source.
    #[must_use]
    pub const fn stage(self) -> ImageStage {
        self.stage
    }

    /// Whether the source image equals the target image; stages never map implicitly.
    #[must_use]
    pub fn matches(self, element: Element) -> bool {
        Some(self) == Self::for_element(element)
    }

    /// Image anchor implied by an address element; semantic types imply none.
    pub(crate) const fn for_element(element: Element) -> Option<Self> {
        match element.as_address() {
            Some(address) => Some(Self {
                input: address.input(),
                stage: address.address().stage(),
            }),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::{StageAddress, VirtualAddress};
    #[test]
    fn an_anchor_matches_only_its_byte_identity_and_image_stage() {
        let input = InputIdentity::of_content(b"file bytes");
        let target = Element::new(input, StageAddress::RuntimeImage(VirtualAddress::new(4096)));
        let exact = ImageAnchor::builder()
            .input(input)
            .stage(ImageStage::RuntimeImage)
            .build();
        assert!(exact.matches(target));
        assert_eq!(exact.input(), input);
        assert_eq!(exact.stage(), ImageStage::RuntimeImage);
        assert!(
            !ImageAnchor::builder()
                .input(input)
                .stage(ImageStage::FileImage)
                .build()
                .matches(target)
        );
        assert!(
            !ImageAnchor::builder()
                .input(InputIdentity::of_content(b"runtime bytes"))
                .stage(ImageStage::RuntimeImage)
                .build()
                .matches(target)
        );
        let encoded = serde_json::to_string(&exact).unwrap();
        assert_eq!(
            serde_json::from_str::<ImageAnchor>(&encoded).unwrap(),
            exact
        );
        let mut fields = serde_json::to_value(exact).unwrap();
        fields["extra"] = true.into();
        assert!(serde_json::from_value::<ImageAnchor>(fields).is_err());
    }
}
