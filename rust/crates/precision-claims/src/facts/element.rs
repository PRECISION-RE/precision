use super::AddressElement;
use precision_binary_model::{InputIdentity, StageAddress};
use precision_types::TypeId;
use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

/// Address-bound or address-independent program entity a fact describes.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, WireModel,
)]
#[serde(untagged, deny_unknown_fields)]
#[wire(view = ElementView)]
pub enum Element {
    /// Address in one input image.
    Address(AddressElement),
    /// Semantic type, without an implied binary input or address.
    Type {
        /// Source-scoped semantic identity.
        type_id: TypeId,
    },
}

impl Element {
    /// Element at `address` of the input `input`.
    #[must_use]
    pub const fn new(input: InputIdentity, address: StageAddress) -> Self {
        Self::Address(
            AddressElement::builder()
                .input(input)
                .address(address)
                .build(),
        )
    }

    /// Input of an address element; independent types have none.
    #[must_use]
    pub const fn input(&self) -> Option<InputIdentity> {
        match self.as_address() {
            Some(element) => Some(element.input()),
            None => None,
        }
    }

    /// Address and image stage; independent types have neither.
    #[must_use]
    pub const fn address(&self) -> Option<StageAddress> {
        match self.as_address() {
            Some(element) => Some(element.address()),
            None => None,
        }
    }

    /// Address identity, absent for an independent semantic type.
    #[must_use]
    pub const fn as_address(&self) -> Option<AddressElement> {
        match self {
            Self::Address(element) => Some(*element),
            Self::Type { .. } => None,
        }
    }

    /// Semantic type identity, absent for an address element.
    #[must_use]
    pub const fn type_id(&self) -> Option<TypeId> {
        match self {
            Self::Type { type_id } => Some(*type_id),
            Self::Address(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};

    use super::Element;

    fn input(content: &[u8]) -> InputIdentity {
        InputIdentity::of_content(content)
    }

    #[test]
    fn serialises_as_its_input_and_its_stage_address() {
        let identity = input(b"a");
        let element = Element::new(
            identity,
            StageAddress::RuntimeImage(VirtualAddress::new(4096)),
        );
        assert_eq!(
            serde_json::to_string(&element).unwrap(),
            format!(
                r#"{{"input":"{identity}","address":{{"stage":"runtime_image","address":"4096"}}}}"#
            )
        );
    }

    #[test]
    fn elements_order_by_input_then_stage_then_address() {
        let (first, second) = if input(b"a") < input(b"b") {
            (input(b"a"), input(b"b"))
        } else {
            (input(b"b"), input(b"a"))
        };
        let file = Element::new(first, StageAddress::FileImage(FileOffset::new(9)));
        let low = Element::new(first, StageAddress::RuntimeImage(VirtualAddress::new(1)));
        let high = Element::new(first, StageAddress::RuntimeImage(VirtualAddress::new(2)));
        let other_input = Element::new(second, StageAddress::FileImage(FileOffset::new(0)));
        assert!(file < low && low < high && high < other_input);
    }

    #[test]
    fn the_same_address_of_two_inputs_is_two_elements() {
        let address = StageAddress::RuntimeImage(VirtualAddress::new(4096));
        assert_ne!(
            Element::new(input(b"a"), address),
            Element::new(input(b"b"), address)
        );
    }

    #[test]
    fn semantic_types_have_no_implied_image_and_reject_mixed_subjects() {
        let type_id: precision_types::TypeId = "01".repeat(32).parse().unwrap();
        let element = Element::Type { type_id };
        assert_eq!(element.type_id(), Some(type_id));
        assert_eq!(element.input(), None);
        assert_eq!(element.address(), None);
        assert_eq!(element.as_address(), None);
        let text = serde_json::to_string(&element).unwrap();
        assert_eq!(text, format!(r#"{{"type_id":"{type_id}"}}"#));
        assert_eq!(serde_json::from_str::<Element>(&text).unwrap(), element);
        let address = Element::new(input(b"a"), StageAddress::FileImage(FileOffset::new(0)));
        assert_eq!(address.type_id(), None);
        assert_eq!(address.input(), Some(input(b"a")));
        assert!(address < element);
        let mut mixed = serde_json::to_value(address).unwrap();
        mixed["type_id"] = type_id.to_string().into();
        assert!(serde_json::from_value::<Element>(mixed).is_err());
        for malformed in [
            "{}",
            r#"{"type_id":"wrong"}"#,
            r#"{"type_id":"0101","extra":true}"#,
        ] {
            assert!(serde_json::from_str::<Element>(malformed).is_err());
        }
    }
}
