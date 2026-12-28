use std::ops::ControlFlow;

use precision_binary_model::{ImageStage, StageAddress};
use sha2::{Digest, Sha256};

use super::{
    identity_elements::IdentityElements, identity_integer::IdentityInteger,
    identity_text::IdentityText,
};
use crate::facts::FactKey;

/// Hashes typed fields into an identifier.
///
/// Text carries its byte length; integers and digests have fixed widths.
pub(crate) struct IdHasher(Sha256);

impl IdHasher {
    /// Hasher whose first field is the `domain` separator.
    pub(crate) fn new(domain: &str) -> Self {
        let mut hasher = Self(Sha256::new());
        hasher.text(domain);
        hasher
    }

    /// Adds a number.
    pub(crate) fn number(&mut self, value: u64) {
        self.0.update(value.to_be_bytes());
    }

    /// Adds a length-prefixed text.
    pub(crate) fn text(&mut self, text: &str) {
        let Ok(ControlFlow::Continue(())) = self.text_from(text);
    }

    /// Adds decoded text with its complete UTF-8 byte length.
    ///
    /// # Errors
    /// Original character traversal or decoded-length refusal.
    pub(crate) fn text_from<T: IdentityText>(
        &mut self,
        text: T,
    ) -> Result<ControlFlow<T::Stop>, T::Error> {
        let length = match text.utf8_len()? {
            ControlFlow::Continue(length) => length,
            ControlFlow::Break(stop) => return Ok(ControlFlow::Break(stop)),
        };
        self.number(length as u64);
        text.append_utf8(&mut self.0)
    }

    /// Adds the producing name and version in their semantic field order.
    ///
    /// # Errors
    /// Original name or version text refusal.
    pub(crate) fn producer_from<Text: IdentityText>(
        &mut self,
        name: Text,
        version: Text,
    ) -> Result<ControlFlow<Text::Stop>, Text::Error> {
        if let ControlFlow::Break(stop) = self.text_from(name)? {
            return Ok(ControlFlow::Break(stop));
        }
        self.text_from(version)
    }

    /// Adds one retained attribution field and its original decoded value.
    ///
    /// # Errors
    /// Original attribution text refusal.
    pub(crate) fn attribution_entry_from<Text: IdentityText>(
        &mut self,
        field: precision_attribution::AttributionField,
        value: Text,
    ) -> Result<ControlFlow<Text::Stop>, Text::Error> {
        self.text(field.name());
        self.text_from(value)
    }

    /// Adds optional text with its semantic presence marker.
    ///
    /// # Errors
    /// Original present-text refusal.
    pub(crate) fn optional_text_from<Text: IdentityText>(
        &mut self,
        text: Option<Text>,
    ) -> Result<ControlFlow<Text::Stop>, Text::Error> {
        if let Some(text) = text {
            self.number(1);
            self.text_from(text)
        } else {
            self.number(0);
            Ok(ControlFlow::Continue(()))
        }
    }

    /// Adds decoded name text and its semantic naming role.
    ///
    /// # Errors
    /// Original decoded name refusal.
    pub(crate) fn name_from<Text: IdentityText>(
        &mut self,
        name: Text,
        role: crate::NameRole,
    ) -> Result<ControlFlow<Text::Stop>, Text::Error> {
        if let ControlFlow::Break(stop) = self.text_from(name)? {
            return Ok(ControlFlow::Break(stop));
        }
        self.text(role.name());
        Ok(ControlFlow::Continue(()))
    }

    /// Adds complete switch storage geometry and its address interpretation.
    pub(crate) fn switch_layout(&mut self, layout: &crate::SwitchLayout) {
        self.stage_address(layout.storage().start());
        self.number(layout.storage().length());
        self.number(layout.entry_size().get());
        match layout.encoding() {
            crate::SwitchEntryEncoding::Absolute {} => self.text("absolute"),
            crate::SwitchEntryEncoding::Relative { base } => {
                self.text("relative");
                self.stage_address(base);
            }
        }
    }

    /// Adds reference kind, stage-qualified target and asserted membership.
    pub(crate) fn reference_assertion(&mut self, assertion: &crate::ReferenceAssertion) {
        self.text(assertion.reference().kind().name());
        self.stage_address(assertion.reference().target());
        self.text(assertion.membership().name());
    }

    /// Adds a fixed-size digest.
    pub(crate) fn digest(&mut self, digest: &[u8; 32]) {
        self.0.update(digest);
    }

    fn type_id(&mut self, identity: precision_types::TypeId) {
        identity.with_hexadecimal_text(|text| self.text(text));
    }

    /// Adds a typed subject, fact kind and optional component.
    pub(crate) fn fact_key(&mut self, key: &FactKey) {
        self.fact_coordinates(key.element(), key.kind(), key.component());
    }

    /// Adds a fact whose typed coordinates have already been validated by the source.
    pub(crate) fn fact_coordinates(
        &mut self,
        element: crate::Element,
        kind: crate::FactKind,
        component: Option<crate::FactComponent>,
    ) {
        match element {
            crate::Element::Address(element) => {
                self.digest(element.input().digest());
                self.stage_address(element.address());
            }
            crate::Element::Type { type_id } => {
                self.text("type_element");
                self.type_id(type_id);
            }
        }
        self.text(kind.name());
        if let Some(component) = component {
            self.text("fact_component");
            match component {
                crate::FactComponent::Parameter { index } => {
                    self.text("parameter");
                    self.number(u64::from(index.get()));
                }
                crate::FactComponent::Return { index } => {
                    self.text("return");
                    self.number(u64::from(index.get()));
                }
                crate::FactComponent::StackCleanup {} => self.text("stack_cleanup"),
                crate::FactComponent::TypeShape {} => self.text("type_shape"),
                crate::FactComponent::TypeSize {} => self.text("type_size"),
                crate::FactComponent::ParameterCount {} => self.text("parameter_count"),
                crate::FactComponent::ParameterList {} => self.text("parameter_list"),
                crate::FactComponent::Field { index, property } => {
                    self.text("field");
                    self.number(u64::from(index.get()));
                    self.text(property.name());
                }
            }
        }
    }

    /// Adds prototype payload within an identified fact component.
    /// Stable semantic fields, independent of serialization and enum discriminants.
    pub(crate) fn prototype(&mut self, assertion: &crate::PrototypeAssertion) {
        use crate::PrototypeAssertion;
        match assertion {
            PrototypeAssertion::Type { type_id } => {
                self.text("type");
                self.type_id(*type_id);
            }
            PrototypeAssertion::ParameterType { index, type_id } => {
                self.text("parameter_type");
                self.number(u64::from(index.get()));
                self.type_id(*type_id);
            }
            PrototypeAssertion::ReturnType { index, type_id } => {
                self.text("return_type");
                self.number(u64::from(index.get()));
                self.type_id(*type_id);
            }
            PrototypeAssertion::ParameterCount { count } => {
                self.text("parameter_count");
                self.number(count.get());
            }
            PrototypeAssertion::ParameterList { kind } => {
                self.text("parameter_list");
                self.text(match kind {
                    precision_types::ParameterListKind::Fixed => "fixed",
                    precision_types::ParameterListKind::Variadic => "variadic",
                });
            }
        }
    }

    /// Type-definition payload; exact and lower-bound widths remain distinct assertions.
    pub(crate) fn data_type(&mut self, assertion: &crate::DataTypeAssertion) {
        use crate::DataTypeAssertion;
        match assertion {
            DataTypeAssertion::Type { type_id } => {
                self.text("type");
                self.type_id(*type_id);
            }
            DataTypeAssertion::Shape { shape } => {
                self.text("shape");
                self.type_shape(*shape);
            }
            DataTypeAssertion::Size { bits } => {
                self.text("size");
                self.number(bits.get());
            }
            DataTypeAssertion::MinimumSize { bits } => {
                self.text("minimum_size");
                self.number(bits.get());
            }
            DataTypeAssertion::FieldPresence { index, presence } => {
                self.text("field_presence");
                self.number(u64::from(index.get()));
                self.text(match presence {
                    precision_types::FieldPresence::Present => "present",
                    precision_types::FieldPresence::Absent => "absent",
                });
            }
            DataTypeAssertion::FieldName { index, name } => {
                let Ok(ControlFlow::Continue(())) = self.field_name_from(*index, name.as_str());
            }
            DataTypeAssertion::FieldType { index, type_id } => {
                self.text("field_type");
                self.number(u64::from(index.get()));
                self.type_id(*type_id);
            }
            DataTypeAssertion::FieldOffset { index, bits } => {
                self.text("field_offset");
                self.number(u64::from(index.get()));
                self.number(bits.get());
            }
            DataTypeAssertion::FieldSize { index, bits } => {
                self.text("field_size");
                self.number(u64::from(index.get()));
                self.number(bits.get());
            }
            DataTypeAssertion::FieldMinimumSize { index, bits } => {
                self.text("field_minimum_size");
                self.number(u64::from(index.get()));
                self.number(bits.get());
            }
            DataTypeAssertion::Prototype { assertion } => {
                self.text("prototype");
                self.prototype(assertion);
            }
            DataTypeAssertion::ObservedInteger { value } => {
                let Ok(ControlFlow::Continue(())) = self.observed_integer_from(None, value);
            }
            DataTypeAssertion::FieldObservedInteger { index, value } => {
                let Ok(ControlFlow::Continue(())) = self.observed_integer_from(Some(*index), value);
            }
        }
    }

    /// Adds one independently identified field name.
    ///
    /// # Errors
    /// Original decoded field-name refusal.
    pub(crate) fn field_name_from<Text: IdentityText>(
        &mut self,
        index: precision_types::FieldIndex,
        name: Text,
    ) -> Result<ControlFlow<Text::Stop>, Text::Error> {
        self.text("field_name");
        self.number(u64::from(index.get()));
        self.text_from(name)
    }

    /// Adds a mathematical-integer assertion in its optional field scope.
    ///
    /// # Errors
    /// Original canonical integer length or byte refusal.
    pub(crate) fn observed_integer_from<Integer: IdentityInteger>(
        &mut self,
        index: Option<precision_types::FieldIndex>,
        value: Integer,
    ) -> Result<ControlFlow<Integer::Stop>, Integer::Error> {
        match index {
            Some(index) => {
                self.text("field_observed_integer");
                self.number(u64::from(index.get()));
            }
            None => self.text("observed_integer"),
        }
        self.integer_from(value)
    }

    /// Adds complete canonical signed bytes with their typed length prefix.
    ///
    /// # Errors
    /// Original byte-length or replay refusal; the caller must discard the incomplete hasher.
    pub(crate) fn integer_from<T: IdentityInteger>(
        &mut self,
        value: T,
    ) -> Result<ControlFlow<T::Stop>, T::Error> {
        let length = match value.signed_bytes_len()? {
            ControlFlow::Continue(length) => length,
            ControlFlow::Break(stop) => return Ok(ControlFlow::Break(stop)),
        };
        self.number(length);
        value.append_signed_bytes(&mut self.0)
    }

    /// Adds a complete counted sequence through its fixed semantic field encoder.
    ///
    /// # Errors
    /// Original count or element replay refusal; the caller must discard the incomplete hasher.
    pub(crate) fn elements_from<Elements: IdentityElements>(
        &mut self,
        elements: Elements,
        mut append: impl FnMut(&mut Self, Elements::Element),
    ) -> Result<ControlFlow<Elements::Stop>, Elements::Error> {
        let count = match elements.element_count()? {
            ControlFlow::Continue(count) => count,
            ControlFlow::Break(stop) => return Ok(ControlFlow::Break(stop)),
        };
        self.number(count);
        elements.visit_elements(&mut |element| append(self, element))
    }

    fn type_shape(&mut self, shape: precision_types::TypeShape) {
        use precision_types::{
            ArrayExtent, PrimitiveEncoding, Qualifier, RecordKind, ReferenceKind, TypeShape,
        };
        match shape {
            TypeShape::Primitive { encoding } => {
                self.text("primitive");
                self.text(match encoding {
                    PrimitiveEncoding::Void => "void",
                    PrimitiveEncoding::Boolean => "boolean",
                    PrimitiveEncoding::SignedInteger => "signed_integer",
                    PrimitiveEncoding::UnsignedInteger => "unsigned_integer",
                    PrimitiveEncoding::Float => "float",
                    PrimitiveEncoding::ComplexFloat => "complex_float",
                    PrimitiveEncoding::Character => "character",
                    PrimitiveEncoding::SignedCharacter => "signed_character",
                    PrimitiveEncoding::UnsignedCharacter => "unsigned_character",
                });
            }
            TypeShape::Pointer { target } => {
                self.text("pointer");
                self.type_id(target);
            }
            TypeShape::MemberPointer {
                containing_type,
                target,
            } => {
                self.text("member_pointer");
                self.type_id(containing_type);
                self.type_id(target);
            }
            TypeShape::Reference { target, category } => {
                self.text("reference");
                self.type_id(target);
                self.text(match category {
                    ReferenceKind::Lvalue => "lvalue",
                    ReferenceKind::Rvalue => "rvalue",
                });
            }
            TypeShape::Array { element, extent } => {
                self.text("array");
                self.type_id(element);
                match extent {
                    ArrayExtent::Unknown {} => self.text("unknown"),
                    ArrayExtent::Known { count } => {
                        self.text("known");
                        self.number(count.get());
                    }
                }
            }
            TypeShape::Record { category } => {
                self.text("record");
                self.text(match category {
                    RecordKind::Structure => "structure",
                    RecordKind::Class => "class",
                    RecordKind::Union => "union",
                });
            }
            TypeShape::Enumeration { underlying } => {
                self.text("enumeration");
                match underlying {
                    None => self.number(0),
                    Some(type_id) => {
                        self.number(1);
                        self.type_id(type_id);
                    }
                }
            }
            TypeShape::Alias { target } => {
                self.text("alias");
                self.type_id(target);
            }
            TypeShape::Qualified { target, qualifier } => {
                self.text("qualified");
                self.type_id(target);
                self.text(match qualifier {
                    Qualifier::Const => "const",
                    Qualifier::Volatile => "volatile",
                    Qualifier::Restrict => "restrict",
                });
            }
            TypeShape::Function {} => self.text("function"),
        }
    }

    pub(crate) fn convention(&mut self, assertion: &crate::ConventionAssertion) {
        use crate::ConventionAssertion;
        match assertion {
            ConventionAssertion::Label { name } => {
                let Ok(ControlFlow::Continue(())) = self.convention_label_from(name.as_str());
            }
            ConventionAssertion::StackCleanup { bytes } => {
                self.text("stack_cleanup");
                self.number(bytes.get());
            }
            ConventionAssertion::ParameterLocation { storage, .. }
            | ConventionAssertion::ReturnLocation { storage, .. } => {
                let Ok(ControlFlow::Continue(())) =
                    self.convention_storage_from(storage.size(), storage.pieces().copied());
            }
        }
    }

    /// Adds the declared convention label without implicit storage assignments.
    ///
    /// # Errors
    /// Original decoded label refusal.
    pub(crate) fn convention_label_from<Text: IdentityText>(
        &mut self,
        name: Text,
    ) -> Result<ControlFlow<Text::Stop>, Text::Error> {
        self.text("label");
        self.text_from(name)
    }

    /// Adds physical convention storage within its identified fact component.
    ///
    /// # Errors
    /// Original counted-piece replay refusal.
    pub(crate) fn convention_storage_from<
        Elements: IdentityElements<Element = precision_abi::StoragePiece>,
    >(
        &mut self,
        size: precision_binary_model::BitCount,
        pieces: Elements,
    ) -> Result<ControlFlow<Elements::Stop>, Elements::Error> {
        self.text("storage");
        self.storage_from(size, pieces)
    }

    /// Adds the declared value size and its ordered physical mappings.
    ///
    /// # Errors
    /// Original counted-piece replay refusal.
    pub(crate) fn storage_from<
        Elements: IdentityElements<Element = precision_abi::StoragePiece>,
    >(
        &mut self,
        size: precision_binary_model::BitCount,
        pieces: Elements,
    ) -> Result<ControlFlow<Elements::Stop>, Elements::Error> {
        self.number(size.get());
        self.elements_from(pieces, Self::storage_piece)
    }

    fn storage_piece(&mut self, piece: precision_abi::StoragePiece) {
        use precision_abi::StorageLocation;
        use precision_binary_model::{X86Register, X86Register32};
        self.number(piece.value_offset().get());
        match piece.location() {
            StorageLocation::Register { slice } => {
                self.text("register");
                match slice.register() {
                    X86Register::General { register } => {
                        self.text("general");
                        self.text(match register {
                            X86Register32::Eax => "eax",
                            X86Register32::Ecx => "ecx",
                            X86Register32::Edx => "edx",
                            X86Register32::Ebx => "ebx",
                            X86Register32::Esp => "esp",
                            X86Register32::Ebp => "ebp",
                            X86Register32::Esi => "esi",
                            X86Register32::Edi => "edi",
                        });
                    }
                    X86Register::FloatingPoint { index } => {
                        self.text("floating_point");
                        self.number(u64::from(index.get()));
                    }
                    X86Register::Mmx { index } => {
                        self.text("mmx");
                        self.number(u64::from(index.get()));
                    }
                    X86Register::Xmm { index } => {
                        self.text("xmm");
                        self.number(u64::from(index.get()));
                    }
                }
                self.number(slice.offset().get());
                self.number(slice.size().get());
            }
            StorageLocation::Stack { location } => {
                self.text("stack");
                self.0.update(location.offset().get().to_be_bytes());
                self.number(location.size().get());
            }
        }
    }

    /// Adds an image stage without mapping its address space.
    pub(crate) fn image_stage(&mut self, stage: ImageStage) {
        self.text(match stage {
            ImageStage::FileImage => "file_image",
            ImageStage::RuntimeImage => "runtime_image",
        });
    }

    /// Adds one explicit normalized source-image anchor.
    pub(crate) fn image_anchor(&mut self, anchor: crate::ImageAnchor) {
        self.text("image_anchor");
        self.digest(anchor.input().digest());
        self.image_stage(anchor.stage());
    }

    /// Adds an image stage and its position.
    pub(crate) fn stage_address(&mut self, address: StageAddress) {
        self.image_stage(address.stage());
        self.number(address.get());
    }

    /// Adds the exact typed member scope used by conflicts and causal decisions.
    pub(crate) fn conflict_member(&mut self, member: crate::ConflictMember) {
        match member {
            crate::ConflictMember::CallTarget { target } => {
                self.text("set_member");
                self.stage_address(target);
            }
            crate::ConflictMember::SwitchTarget { target } => {
                self.text("switch_member");
                self.stage_address(target);
            }
            crate::ConflictMember::CrossReference { reference } => {
                self.text("reference_member");
                self.stage_address(reference.target());
                self.text(reference.kind().name());
            }
        }
    }

    /// Adds decision identity while leaving examined analysis outside its frame.
    ///
    /// # Errors
    /// Original predecessor count or replay refusal.
    pub(crate) fn decision_from<Elements: IdentityElements<Element = crate::ClaimId>>(
        &mut self,
        conflict: crate::ConflictId,
        member: Option<crate::ConflictMember>,
        predecessors: Elements,
    ) -> Result<ControlFlow<Elements::Stop>, Elements::Error> {
        self.decision_prefix(conflict, member);
        self.predecessors_from(predecessors)
    }

    /// Adds the fixed decision scope before its canonical predecessor sequence.
    pub(crate) fn decision_prefix(
        &mut self,
        conflict: crate::ConflictId,
        member: Option<crate::ConflictMember>,
    ) {
        self.text(super::constants::CLAIM_DECISION_TAG);
        conflict.with_hexadecimal_text(|text| self.text(text));
        match member {
            Some(member) => {
                self.number(1);
                self.conflict_member(member);
            }
            None => self.number(0),
        }
    }

    /// Adds the complete canonical predecessor identifiers.
    ///
    /// # Errors
    /// Original predecessor count or replay refusal.
    pub(crate) fn predecessors_from<Elements: IdentityElements<Element = crate::ClaimId>>(
        &mut self,
        predecessors: Elements,
    ) -> Result<ControlFlow<Elements::Stop>, Elements::Error> {
        self.elements_from(predecessors, |hasher, predecessor| {
            hasher.digest(predecessor.digest());
        })
    }

    /// Adds canonical destination memberships and their completeness assertion.
    pub(crate) fn target_set(&mut self, targets: &crate::value::SetAssertion<StageAddress>) {
        let Ok(ControlFlow::Continue(())) =
            self.targets_from(targets.extent(), targets.members().iter().copied());
    }

    /// Adds destination completeness and ordered stage-qualified members.
    ///
    /// # Errors
    /// Original counted-target replay refusal.
    pub(crate) fn targets_from<Elements: IdentityElements<Element = StageAddress>>(
        &mut self,
        extent: crate::value::SetExtent,
        targets: Elements,
    ) -> Result<ControlFlow<Elements::Stop>, Elements::Error> {
        self.target_extent(extent);
        self.elements_from(targets, Self::stage_address)
    }

    /// Adds the declared completeness of a sequence of targets.
    pub(crate) fn target_extent(&mut self, extent: crate::value::SetExtent) {
        self.text(extent.name());
    }

    /// Adds ordered ranges with their stage-qualified starts and exact lengths.
    pub(crate) fn ranges(
        &mut self,
        ranges: impl ExactSizeIterator<Item = precision_binary_model::StageRange>,
    ) {
        let Ok(ControlFlow::Continue(())) = self.elements_from(ranges, Self::stage_range);
    }

    /// Adds one complete stage-qualified range.
    pub(crate) fn stage_range(&mut self, range: precision_binary_model::StageRange) {
        self.stage_address(range.start());
        self.number(range.length());
    }

    /// The identifier of everything added.
    pub(crate) fn finish(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

#[cfg(test)]
mod tests {
    use super::super::error::IdentityTextError;
    use super::IdHasher;
    use precision_wire_model::{CharacterVisitor, ProjectionError, WireCharacters, WireText};
    use std::ops::ControlFlow;

    #[derive(Debug)]
    struct CharacterText<'text> {
        text: &'text str,
        declared_bytes: usize,
        completion: ControlFlow<()>,
    }

    impl WireCharacters for CharacterText<'_> {
        fn utf8_len(&self) -> usize {
            self.declared_bytes
        }

        fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
            for character in self.text.chars() {
                visitor(character)?;
            }
            self.completion
        }
    }

    #[test]
    fn an_existing_typed_stop_precedes_text_length_and_hash_effects() {
        #[derive(Debug)]
        struct Unvisited;

        impl WireCharacters for Unvisited {
            fn utf8_len(&self) -> usize {
                panic!("text length after typed stop")
            }

            fn visit_characters(&self, _: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
                panic!("text traversal after typed stop")
            }
        }

        let mut hasher = IdHasher::new("prior-typed-stop");
        let expected = IdHasher::new("prior-typed-stop").finish();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert_eq!(
                hasher.text_from(WireText::Characters(&Unvisited)).unwrap(),
                ControlFlow::Break(())
            );
            Err::<(), _>(std::io::Error::other("original stop"))
        });
        let Err(precision_wire_model::TypedFailureBoundaryError::Operation(error)) = outcome else {
            panic!("original typed stop was not returned");
        };
        assert_eq!(error.to_string(), "original stop");
        assert_eq!(hasher.finish(), expected);
    }

    #[test]
    fn decoded_text_uses_exact_utf8_lengths_and_raw_bytes_in_the_shared_identity_frame() {
        use sha2::{Digest, Sha256};
        let domain = "decoded-text-frame";
        let following = "following-field";
        for text in [
            "",
            "ascii",
            "Entrée-𐐀-\"\\",
            "cli-é-𐐀",
            "preuve-é-𐐀-\"\\",
            "\0\n\t",
        ] {
            let characters = CharacterText {
                text,
                declared_bytes: text.len(),
                completion: ControlFlow::Continue(()),
            };
            let mut expected = Sha256::new();
            expected.update((domain.len() as u64).to_be_bytes());
            expected.update(domain.as_bytes());
            expected.update(7_u64.to_be_bytes());
            expected.update((text.len() as u64).to_be_bytes());
            expected.update(text.as_bytes());
            expected.update((following.len() as u64).to_be_bytes());
            expected.update(following.as_bytes());
            let expected: [u8; 32] = expected.finalize().into();
            let mut owned = IdHasher::new(domain);
            owned.number(7);
            owned.text(text);
            owned.text(following);
            assert_eq!(owned.finish(), expected);
            for source in [WireText::Utf8(text), WireText::Characters(&characters)] {
                let mut borrowed = IdHasher::new(domain);
                borrowed.number(7);
                assert_eq!(
                    borrowed.text_from(source).unwrap(),
                    ControlFlow::Continue(())
                );
                borrowed.text(following);
                assert_eq!(borrowed.finish(), expected);
            }
        }
    }

    #[test]
    fn text_length_and_character_protocol_refusals_remain_distinct() {
        let mut hasher = IdHasher::new("decoded-text-refusals");
        assert!(matches!(
            hasher.text_from(WireText::Characters(&CharacterText {
                text: "é",
                declared_bytes: 1,
                completion: ControlFlow::Continue(())
            })),
            Err(IdentityTextError::LengthExceeded {
                declared_bytes: 1,
                observed_bytes: 2
            })
        ));
        assert!(matches!(
            hasher.text_from(WireText::Characters(&CharacterText {
                text: "é",
                declared_bytes: 3,
                completion: ControlFlow::Continue(())
            })),
            Err(IdentityTextError::LengthMismatch {
                declared_bytes: 3,
                actual_bytes: 2
            })
        ));
        assert!(matches!(
            hasher.text_from(WireText::Characters(&CharacterText {
                text: "é",
                declared_bytes: 2,
                completion: ControlFlow::Break(())
            })),
            Err(IdentityTextError::Projection(
                ProjectionError::ProducerStopped
            ))
        ));
    }

    #[test]
    fn scoped_type_text_preserves_the_exact_length_prefixed_identity() {
        for digest in [[0; 32], [1; 32], [127; 32], [128; 32], [255; 32]] {
            let identity = precision_types::TypeId::from_digest(digest);
            let mut borrowed = IdHasher::new("typed-identity-test");
            borrowed.number(7);
            borrowed.type_id(identity);
            borrowed.text("following-field");
            let mut established = IdHasher::new("typed-identity-test");
            established.number(7);
            established.text(&identity.to_string());
            established.text("following-field");
            assert_eq!(borrowed.finish(), established.finish());
        }
    }

    #[test]
    fn signed_integer_iteration_preserves_the_exact_typed_length_and_bytes() {
        use sha2::{Digest, Sha256};
        let mut samples = vec![
            vec![0],
            vec![255],
            vec![127],
            vec![128],
            vec![0, 128],
            vec![255, 127],
        ];
        for leading in [1, 128] {
            let mut bytes = vec![leading];
            bytes.extend(std::iter::repeat_n(0, 65536));
            samples.push(bytes);
        }
        let domain = "signed-integer-view";
        for bytes in samples {
            let value = precision_types::IntegerValue::from_canonical_bytes_be(&bytes).unwrap();
            let mut actual = IdHasher::new(domain);
            assert_eq!(
                actual.integer_from(&value).unwrap(),
                ControlFlow::Continue(())
            );
            let mut expected = Sha256::new();
            expected.update((domain.len() as u64).to_be_bytes());
            expected.update(domain.as_bytes());
            expected.update((bytes.len() as u64).to_be_bytes());
            expected.update(&bytes);
            let expected: [u8; 32] = expected.finalize().into();
            assert_eq!(actual.finish(), expected);
        }
    }

    #[test]
    fn member_pointer_identity_names_the_containing_type_and_target_separately() {
        use precision_types::{TypeId, TypeShape};
        let containing_type = TypeId::from_digest([1; 32]);
        let target = TypeId::from_digest([2; 32]);
        let other = TypeId::from_digest([3; 32]);
        let identities: std::collections::BTreeSet<_> = [
            TypeShape::MemberPointer {
                containing_type,
                target,
            },
            TypeShape::MemberPointer {
                containing_type: other,
                target,
            },
            TypeShape::MemberPointer {
                containing_type,
                target: other,
            },
            TypeShape::Pointer { target },
        ]
        .into_iter()
        .map(|shape| {
            let mut hasher = IdHasher::new("member-pointer-test");
            hasher.type_shape(shape);
            hasher.finish()
        })
        .collect();
        assert_eq!(identities.len(), 4);
    }

    #[test]
    fn semantic_payload_hashes_match_an_independent_python_field_encoder() {
        use crate::{DataTypeAssertion, PrototypeAssertion};
        use precision_abi::ReturnIndex;
        use precision_binary_model::{BitCount, ElementCount};
        use precision_types::{ArrayExtent, FieldIndex, TypeId, TypeShape};
        let identity = TypeId::from_digest([1; 32]);
        for (assertion, expected) in [
            (
                DataTypeAssertion::ObservedInteger {
                    value: precision_types::IntegerValue::from_signed_bytes_be(&[0, 128]),
                },
                "ada2c1e73f700c4120c2013ff5570053722cf7a83f62898efec0cf6f27e561bc",
            ),
            (
                DataTypeAssertion::FieldObservedInteger {
                    index: FieldIndex::new(u32::MAX),
                    value: precision_types::IntegerValue::from_signed_bytes_be(&[255, 127]),
                },
                "d4d993c71267018eb776ab25e6ac2e344c6e6472eb9b89e70fb09bee2f2ef4d9",
            ),
            (
                DataTypeAssertion::Size {
                    bits: BitCount::new(u64::MAX),
                },
                "b1ce22b33fda01f5d756324c420d6f75dd0c3f0a360d24a36bc795586307b170",
            ),
            (
                DataTypeAssertion::MinimumSize {
                    bits: BitCount::new(u64::MAX),
                },
                "1946faa9d6586736a957a59face26165989f2ed2a6af9b8e0e6ebfb5c7f8f2e8",
            ),
            (
                DataTypeAssertion::FieldType {
                    index: FieldIndex::new(u32::MAX),
                    type_id: identity,
                },
                "a44d319888c8816d29325c5eb7bb247eef3d726494cd3e7ccc0366f31b3fb3be",
            ),
            (
                DataTypeAssertion::Shape {
                    shape: TypeShape::Array {
                        element: identity,
                        extent: ArrayExtent::Known {
                            count: ElementCount::new(u64::MAX),
                        },
                    },
                },
                "8c5cacb1790b3c1331d6b7976f74a56294fb7d85c50f18c5987e8105f4f5db11",
            ),
            (
                DataTypeAssertion::Prototype {
                    assertion: PrototypeAssertion::ReturnType {
                        index: ReturnIndex::new(u32::MAX),
                        type_id: identity,
                    },
                },
                "42be1442e3ec82e83ee1e96b733d241ca10da98499ae0eee925b0f3f9aca0028",
            ),
        ] {
            let mut hasher = IdHasher::new("type-payload-test");
            hasher.data_type(&assertion);
            assert_eq!(
                crate::ClaimId::from_digest(hasher.finish()).to_string(),
                expected
            );
        }
    }

    fn id_of(fields: &[&str]) -> [u8; 32] {
        let mut hasher = IdHasher::new("test");
        for field in fields {
            hasher.text(field);
        }
        hasher.finish()
    }

    #[test]
    fn the_same_fields_give_the_same_identifier() {
        assert_eq!(id_of(&["a", "b"]), id_of(&["a", "b"]));
    }

    #[test]
    fn a_different_split_of_the_same_characters_gives_another_identifier() {
        assert_ne!(id_of(&["ab", "c"]), id_of(&["a", "bc"]));
    }

    #[test]
    fn another_domain_gives_another_identifier() {
        let mut other = IdHasher::new("other");
        other.text("a");
        assert_ne!(id_of(&["a"]), other.finish());
    }

    #[test]
    fn equal_positions_in_different_image_stages_have_distinct_identifiers() {
        use precision_binary_model::{FileOffset, StageAddress, VirtualAddress};
        let mut file = IdHasher::new("address");
        file.stage_address(StageAddress::FileImage(FileOffset::new(42)));
        let mut runtime = IdHasher::new("address");
        runtime.stage_address(StageAddress::RuntimeImage(VirtualAddress::new(42)));
        assert_ne!(file.finish(), runtime.finish());
    }
    #[test]
    fn target_set_identifiers_preserve_members_stages_and_extent() {
        use crate::value::{SetAssertion, SetExtent};
        use precision_binary_model::{FileOffset, StageAddress, VirtualAddress};
        let members = std::collections::BTreeSet::from([
            StageAddress::RuntimeImage(VirtualAddress::new(9)),
            StageAddress::RuntimeImage(VirtualAddress::new(7)),
        ]);
        let hash = |members, extent| {
            let assertion = SetAssertion::builder()
                .members(members)
                .extent(extent)
                .build();
            let mut hasher = IdHasher::new("target-set-test");
            hasher.target_set(&assertion);
            precision_binary_model::InputIdentity::from_digest(hasher.finish()).to_string()
        };
        let open = hash(members.clone(), SetExtent::Open);
        assert_eq!(
            open,
            "146739f8a87a6be4e8a245832a941a4a37cca0e77d86bd8c350c543065ef979f"
        );
        assert_ne!(open, hash(members, SetExtent::Closed));
        assert_ne!(
            open,
            hash(
                std::collections::BTreeSet::from([
                    StageAddress::FileImage(FileOffset::new(7)),
                    StageAddress::FileImage(FileOffset::new(9)),
                ]),
                SetExtent::Open
            )
        );
    }
    #[test]
    fn scoped_fact_hashes_match_an_independent_field_encoder() {
        use crate::{Element, FactComponent, FactKey, FactKind};
        use precision_abi::{ParameterIndex, ReturnIndex};
        use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
        let key = FactKey::builder()
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .kind(FactKind::Name)
            .build();
        let keys = [
            key,
            key.with_component(FactComponent::Parameter {
                index: ParameterIndex::new(0),
            }),
            key.with_component(FactComponent::Return {
                index: ReturnIndex::new(0),
            }),
            key.with_component(FactComponent::StackCleanup {}),
        ];
        let expected = [
            "5e32aeaf1dd015e21318ab7d8b537916a4086cafe8756494b81d45f8dc2c7b58",
            "f75fb3d538aa73daab17e10c3c09785b33f3e363fbb7113fdd2a0dfc63fb6a0e",
            "144abad4236b0efaddec08dcd1965864ac766fe03ad1953702b884f108922394",
            "5ae9a49acc00ec2d60c22d6e6fccc53ea5f075c18eb707c65fdc6a6ebe0e581a",
        ];
        for (key, expected) in keys.into_iter().zip(expected) {
            let mut hasher = IdHasher::new("fact-key-test");
            hasher.fact_key(&key);
            assert_eq!(base16ct::lower::encode_string(&hasher.finish()), expected);
        }
    }

    #[test]
    fn independent_type_fact_identity_matches_a_separate_python_encoder() {
        let key = crate::FactKey::builder()
            .element(crate::Element::Type {
                type_id: precision_types::TypeId::from_digest([1; 32]),
            })
            .kind(crate::FactKind::Name)
            .build();
        let mut hasher = IdHasher::new("fact-key-test");
        hasher.fact_key(&key);
        assert_eq!(
            base16ct::lower::encode_string(&hasher.finish()),
            "d790bde4de2750b7078f38849c48d0f7205424c0be5d64b75c180080c12b4ab8"
        );
    }
    #[test]
    fn type_component_hashes_match_an_independent_python_encoder() {
        use crate::{Element, FactComponent, FactKey, FactKind};
        use precision_types::{FieldIndex, FieldProperty, TypeId};
        let key = FactKey::builder()
            .element(Element::Type {
                type_id: TypeId::from_digest([1; 32]),
            })
            .kind(FactKind::Name)
            .build();
        let components = [
            FactComponent::TypeShape {},
            FactComponent::TypeSize {},
            FactComponent::ParameterCount {},
            FactComponent::ParameterList {},
            FactComponent::Field {
                index: FieldIndex::new(0),
                property: FieldProperty::Type,
            },
        ];
        let expected = [
            "826322d4589b9e373bad6ccdee232afc5b957498347aa33243d2fec2874fdf68",
            "5cd4ab0f3bf7a85edf9e89ee91cb8bafc4fb0420b32b19987d4a2553a16a66d7",
            "d218ef1b25f77307516e10f1a8512fa42b10508d3db96810d890ce54feeee7df",
            "d01fb63e0c89d3ecdd0943c6f1d2b11afad1dee7c4fdae908284f051f3e778a8",
            "7fcd51bb26156a55d857f27522c7f08901a6d6c120253539c1cf9d5a5ecf3f99",
        ];
        for (component, expected) in components.into_iter().zip(expected) {
            let mut hasher = IdHasher::new("fact-key-test");
            hasher.fact_key(&key.with_component(component));
            assert_eq!(base16ct::lower::encode_string(&hasher.finish()), expected);
        }
    }

    #[test]
    fn storage_hashes_match_independent_register_and_signed_stack_encoders() {
        use precision_abi::{
            RegisterSlice, StackLocation, StorageLocation, StoragePiece, ValueStorage,
        };
        use precision_binary_model::{
            BitCount, ByteDisplacement, X86Register, X86Register32, X86RegisterIndex,
        };
        let register = |register: X86Register, value_offset| {
            StoragePiece::builder()
                .value_offset(BitCount::new(value_offset))
                .location(StorageLocation::Register {
                    slice: RegisterSlice::builder()
                        .register(register)
                        .offset(BitCount::new(0))
                        .size(register.width())
                        .build()
                        .unwrap(),
                })
                .build()
        };
        let value = |size, pieces| {
            ValueStorage::builder()
                .size(BitCount::new(size))
                .pieces(pieces)
                .build()
                .unwrap()
        };
        let mut storage = vec![
            value(
                64,
                vec![
                    register(
                        X86Register::General {
                            register: X86Register32::Ecx,
                        },
                        0,
                    ),
                    register(
                        X86Register::General {
                            register: X86Register32::Ebx,
                        },
                        32,
                    ),
                ],
            ),
            value(
                64,
                vec![
                    StoragePiece::builder()
                        .value_offset(BitCount::new(0))
                        .location(StorageLocation::Stack {
                            location: StackLocation::builder()
                                .offset(ByteDisplacement::new(-4))
                                .size(BitCount::new(64))
                                .build()
                                .unwrap(),
                        })
                        .build(),
                ],
            ),
        ];
        let index = X86RegisterIndex::new(7).unwrap();
        for bank in [
            X86Register::FloatingPoint { index },
            X86Register::Mmx { index },
            X86Register::Xmm { index },
        ] {
            storage.push(value(bank.width().get(), vec![register(bank, 0)]));
        }
        let expected = [
            "398cea26c7da772881afecc4e4576c412c5d6cab715dd8ad1c3e155b92401f91",
            "6b9314e424ca211869d63a266c8a80008838bb37c98ff82db90221519726abba",
            "ea5d58f128d41d86e2b09d13fa2fa69fea226595aa4e13d5ba60f741e19fd6e8",
            "4c5cf7debea32c362789eb47875a14cdb0767cde918bb045727104230ec76f2f",
            "8df95b3ebb82bdf576c46a8bc4ca820eb0043146b782697619a7cdedef5290ae",
        ];
        for (storage, expected) in storage.iter().zip(expected) {
            let mut hasher = IdHasher::new("abi-storage-test");
            assert_eq!(
                hasher
                    .storage_from(storage.size(), storage.pieces().copied())
                    .unwrap(),
                ControlFlow::Continue(())
            );
            assert_eq!(base16ct::lower::encode_string(&hasher.finish()), expected);
        }
    }
}
