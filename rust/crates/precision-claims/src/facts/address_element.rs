use precision_binary_model::{InputIdentity, StageAddress};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Address in one image stage of one input binary.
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
#[serde(deny_unknown_fields)]
#[wire(view = AddressElementView)]
#[wire_source(error = AddressElementSourceError, constructed, buffered_error = AddressElementBufferedSourceError)]
pub struct AddressElement {
    input: InputIdentity,
    address: StageAddress,
}

#[bon::bon]
impl AddressElement {
    /// Binary address bound to its input identity.
    #[must_use]
    #[builder(const, finish_fn = build)]
    pub const fn new(input: InputIdentity, address: StageAddress) -> Self {
        Self { input, address }
    }
    /// Input bytes the address belongs to.
    #[must_use]
    pub const fn input(self) -> InputIdentity {
        self.input
    }
    /// Address and its image stage.
    #[must_use]
    pub const fn address(self) -> StageAddress {
        self.address
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::FileOffset;
    #[test]
    fn address_identity_retains_input_stage_and_canonical_fields() {
        let input = InputIdentity::of_content(b"image");
        let address = StageAddress::FileImage(FileOffset::new(0));
        let element = AddressElement::builder()
            .input(input)
            .address(address)
            .build();
        assert_eq!(element.input(), input);
        assert_eq!(element.address(), address);
        let text = serde_json::to_string(&element).unwrap();
        assert_eq!(
            text,
            format!(r#"{{"input":"{input}","address":{{"stage":"file_image","address":"0"}}}}"#)
        );
        assert_eq!(
            serde_json::from_str::<AddressElement>(&text).unwrap(),
            element
        );
        let mut fields = serde_json::to_value(element).unwrap();
        fields["extra"] = true.into();
        assert!(serde_json::from_value::<AddressElement>(fields).is_err());
    }
}
