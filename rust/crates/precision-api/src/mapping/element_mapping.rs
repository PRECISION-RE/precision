use connectrpc::{ConnectError, ErrorCode};
use precision_binary_model::InputIdentity;
use precision_claims::Element;
use precision_contract::precision::location::v1::ElementRef;

/// The mapping between the element of an input on the wire and in the domain.
#[derive(Debug, Clone, Copy)]
pub struct ElementMapping;

impl ElementMapping {
    /// Typed address or independent semantic type from a generic subject reference.
    ///
    /// # Errors
    ///
    /// An `invalid_argument` response for an absent subject or malformed identity/stage.
    pub fn subject(
        reference: &precision_contract::precision::annotation::v1::SubjectRef,
    ) -> Result<Element, ConnectError> {
        use precision_contract::precision::annotation::v1::subject_ref::Subject;

        match reference.subject.as_ref() {
            Some(Subject::Address(address)) => Self::element(address),
            Some(Subject::Type(reference)) => {
                Self::parse_type(reference).map(|type_id| Element::Type { type_id })
            }
            None => Err(ConnectError::new(
                ErrorCode::InvalidArgument,
                "the subject is required",
            )),
        }
    }

    /// Complete generic subject preserving address stage or independent type identity.
    #[must_use]
    pub fn subject_reference(
        element: Element,
    ) -> precision_contract::precision::annotation::v1::SubjectRef {
        use precision_contract::precision::annotation::v1::{SubjectRef, subject_ref::Subject};

        let subject = match element {
            Element::Address(address) => Subject::from(Self::address_reference(address)),
            Element::Type { type_id } => Subject::from(Self::type_identity(type_id)),
        };
        SubjectRef {
            subject: Some(subject),
            ..SubjectRef::default()
        }
    }

    /// The identity written as `text`.
    ///
    /// # Errors
    ///
    /// An `invalid_argument` error when `text` is not the SHA-256 of an input in lowercase hexadecimal.
    pub fn input(text: &str) -> Result<InputIdentity, ConnectError> {
        text.parse().map_err(|error| {
            ConnectError::new(
                ErrorCode::InvalidArgument,
                format!("{text:?} is not the identity of an input: {error}"),
            )
        })
    }

    /// The element a wire reference names.
    ///
    /// # Errors
    ///
    /// An `invalid_argument` error when the identity is refused or the image stage is not one of the two stages.
    pub fn element(reference: &ElementRef) -> Result<Element, ConnectError> {
        let input = Self::input(&reference.input)?;
        let address =
            super::stage_mapping::StageMapping::parse_address(reference.stage, reference.address)?;
        Ok(Element::new(input, address))
    }

    /// Address reference of an element, absent for an independent type.
    #[must_use]
    pub fn reference(element: &Element) -> Option<ElementRef> {
        element.as_address().map(Self::address_reference)
    }

    fn address_reference(element: precision_claims::AddressElement) -> ElementRef {
        ElementRef {
            input: element.input().to_string(),
            stage: super::stage_mapping::StageMapping::stage(element.address().stage()).into(),
            address: element.address().get(),
            ..ElementRef::default()
        }
    }

    /// Independent semantic type reference, absent for an address element.
    #[must_use]
    pub fn type_reference(
        element: &Element,
    ) -> Option<precision_contract::precision::types::v1::TypeRef> {
        element.type_id().map(Self::type_identity)
    }

    pub(super) fn parse_type(
        reference: &precision_contract::precision::types::v1::TypeRef,
    ) -> Result<precision_types::TypeId, ConnectError> {
        reference.type_id.parse().map_err(|error| {
            ConnectError::new(
                ErrorCode::InvalidArgument,
                "the semantic type identity is invalid",
            )
            .with_source(error)
        })
    }

    /// Shared projection of source-scoped semantic identity.
    pub(super) fn type_identity(
        type_id: precision_types::TypeId,
    ) -> precision_contract::precision::types::v1::TypeRef {
        precision_contract::precision::types::v1::TypeRef {
            type_id: type_id.to_string(),
            ..precision_contract::precision::types::v1::TypeRef::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{FileOffset, InputIdentity, StageAddress, VirtualAddress};
    use precision_claims::Element;
    use precision_contract::precision::location::v1::{ElementRef, ImageStage};

    use super::ElementMapping;

    fn input() -> InputIdentity {
        InputIdentity::of_content(b"image")
    }

    #[test]
    fn an_element_survives_the_round_trip_through_the_wire_at_either_stage() {
        for address in [
            StageAddress::FileImage(FileOffset::new(0x400)),
            StageAddress::RuntimeImage(VirtualAddress::new(0x0040_1000)),
        ] {
            let element = Element::new(input(), address);

            let back =
                ElementMapping::element(&ElementMapping::reference(&element).unwrap()).unwrap();

            assert_eq!(back, element);
        }
    }

    #[test]
    fn a_reference_without_a_stage_is_refused() {
        let reference = ElementRef {
            input: input().to_string(),
            stage: ImageStage::IMAGE_STAGE_UNSPECIFIED.into(),
            address: 1,
            ..ElementRef::default()
        };

        assert!(ElementMapping::element(&reference).is_err());
    }

    #[test]
    fn an_identity_that_is_not_lowercase_hexadecimal_is_refused() {
        assert!(ElementMapping::input("XYZ").is_err());
        assert!(ElementMapping::input(&"A".repeat(64)).is_err());
    }
}
