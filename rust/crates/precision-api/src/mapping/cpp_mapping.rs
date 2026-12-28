use precision_contract::precision::analysis::v1 as wire;
use precision_cpp::{RttiBase, RttiClass, VirtualTable, VirtualTableBoundary};
use precision_msvc::MsvcMetadataDiagnostic;
#[cfg(test)]
use precision_msvc::MsvcMetadataError;
#[cfg(test)]
use wire::__buffa::oneof::static_msvc_diagnostic;
use wire::__buffa::oneof::static_virtual_table_boundary;

/// Candidate C++ metadata and exact typed refusal projection.
#[derive(Debug)]
pub(super) struct CppMapping;

impl CppMapping {
    pub(super) fn class(class: &RttiClass) -> wire::StaticRttiClass {
        wire::StaticRttiClass {
            type_descriptor: class.type_descriptor.get(),
            decorated_name: class.decorated_name.to_string(),
            hierarchy: class.hierarchy.get(),
            attributes: class.attributes,
            bases: class.bases.iter().map(Self::base).collect(),
            ..Default::default()
        }
    }

    fn base(base: &RttiBase) -> wire::StaticRttiBase {
        wire::StaticRttiBase {
            descriptor: base.descriptor.get(),
            type_descriptor: base.type_descriptor.get(),
            decorated_name: base.decorated_name.to_string(),
            contained_bases: base.contained_bases,
            displacement: Some(wire::StaticMemberDisplacement {
                member_offset: base.displacement.member_offset,
                vbtable_pointer_offset: base.displacement.vbtable_pointer_offset,
                vbtable_entry_offset: base.displacement.vbtable_entry_offset,
                ..Default::default()
            })
            .into(),
            attributes: base.attributes,
            class_hierarchy: base
                .class_hierarchy
                .map(precision_binary_model::VirtualAddress::get),
            ..Default::default()
        }
    }

    pub(super) fn table(table: &VirtualTable) -> wire::StaticVirtualTable {
        use static_virtual_table_boundary::Kind;
        let (slot, kind) = match &table.boundary {
            VirtualTableBoundary::MappingEnd { slot } => (slot, Kind::MappingEnd(true)),
            VirtualTableBoundary::FollowingLocator { slot } => (slot, Kind::FollowingLocator(true)),
            VirtualTableBoundary::FollowingTable { slot } => (slot, Kind::FollowingTable(true)),
            VirtualTableBoundary::NonCodePointer { slot, target } => {
                (slot, Kind::NonCodePointer(target.get()))
            }
        };
        wire::StaticVirtualTable {
            address: table.address.get(),
            rtti: table
                .rtti
                .as_ref()
                .map(|rtti| wire::StaticRttiVirtualTable {
                    locator: rtti.locator.get(),
                    type_descriptor: rtti.type_descriptor.get(),
                    object_offset: rtti.object_offset,
                    construction_displacement: rtti.construction_displacement,
                    ..Default::default()
                })
                .into(),
            object_writes: table.object_writes.iter().map(Self::object_write).collect(),
            methods: table
                .methods
                .iter()
                .map(|method| wire::StaticVirtualMethod {
                    index: method.index.get(),
                    slot: method.slot.get(),
                    target: method.target.get(),
                    ..Default::default()
                })
                .collect(),
            boundary: Some(wire::StaticVirtualTableBoundary {
                slot: slot.get(),
                kind: Some(kind),
                ..Default::default()
            })
            .into(),
            ..Default::default()
        }
    }

    fn object_write(
        write: &precision_cpp::ObjectVirtualPointerWrite,
    ) -> wire::StaticObjectVirtualPointerWrite {
        use precision_cpp::VirtualPointerWriteOrigin;
        use wire::StaticVirtualPointerWriteOrigin as Origin;
        let origin = match write.origin {
            VirtualPointerWriteOrigin::ControlFlow => {
                Origin::STATIC_VIRTUAL_POINTER_WRITE_ORIGIN_CONTROL_FLOW
            }
            VirtualPointerWriteOrigin::ByteScan => {
                Origin::STATIC_VIRTUAL_POINTER_WRITE_ORIGIN_BYTE_SCAN
            }
        };
        let base = super::x86_mapping::X86Mapping::register(write.base);
        wire::StaticObjectVirtualPointerWrite {
            instruction: write.instruction.get(),
            origin: origin.into(),
            base: base.into(),
            displacement: write.displacement,
            ..Default::default()
        }
    }

    pub(super) fn diagnostic(diagnostic: &MsvcMetadataDiagnostic) -> wire::StaticMsvcDiagnostic {
        super::msvc_failure_mapping::MsvcFailureMapping::of(diagnostic.address, &diagnostic.cause)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, reason = "wire refusal assertions")]
mod tests {
    use super::*;
    use precision_binary_model::VirtualAddress;
    use precision_bounded_text::TextValueError;
    use static_msvc_diagnostic::Cause;

    fn project(cause: MsvcMetadataError) -> wire::StaticMsvcDiagnostic {
        CppMapping::diagnostic(
            &MsvcMetadataDiagnostic::builder()
                .address(VirtualAddress::new(0x0040_2000))
                .cause(cause)
                .build(),
        )
    }

    #[test]
    fn structural_refusals_preserve_addresses_signatures_and_subtree_indices() {
        let address = VirtualAddress::new(0x0040_2080);
        let projected = project(MsvcMetadataError::Unmapped { address, bytes: 24 });
        assert_eq!(projected.address, 0x0040_2000);
        let Some(Cause::Unmapped(unmapped)) = projected.cause else {
            panic!("unmapped cause required")
        };
        assert_eq!(unmapped.address, address.get());
        assert_eq!(unmapped.byte_count, 24);
        assert!(matches!(
            project(MsvcMetadataError::LocatorSignature { signature: 7 }).cause,
            Some(Cause::LocatorSignature(7))
        ));
        assert!(matches!(
            project(MsvcMetadataError::HierarchySignature { signature: 3 }).cause,
            Some(Cause::HierarchySignature(3))
        ));
        assert!(matches!(
            project(MsvcMetadataError::EmptyHierarchy).cause,
            Some(Cause::EmptyHierarchy(true))
        ));
        let Some(Cause::HierarchyRange(range)) = project(MsvcMetadataError::HierarchyRange {
            index: 2,
            end: 9,
            parent_end: 4,
        })
        .cause
        else {
            panic!("hierarchy range required")
        };
        assert_eq!(
            (range.index, range.base_end_index, range.parent_end_index),
            (2, 9, 4)
        );
        let Some(Cause::DeclaredStructureSize(declared)) =
            project(MsvcMetadataError::DeclaredStructureSize {
                address,
                limit_bytes: 256,
                attempted_bytes: u64::MAX,
            })
            .cause
        else {
            panic!("declared structure size required")
        };
        assert_eq!(
            (
                declared.address,
                declared.limit_bytes,
                declared.attempted_bytes
            ),
            (address.get(), 256, u64::MAX)
        );
        let Some(Cause::RootMismatch(root)) = project(MsvcMetadataError::RootMismatch {
            expected: address,
            actual: VirtualAddress::new(0x0040_20a0),
        })
        .cause
        else {
            panic!("root mismatch required")
        };
        assert_eq!(
            (root.expected_address, root.actual_address),
            (address.get(), 0x0040_20a0)
        );
        assert!(matches!(
            project(MsvcMetadataError::TypeDecoration { address }).cause,
            Some(Cause::TypeDecoration(0x0040_2080))
        ));
        assert!(matches!(
            project(MsvcMetadataError::MissingBaseHierarchy { address }).cause,
            Some(Cause::MissingBaseHierarchy(0x0040_2080))
        ));
        let Some(Cause::UnterminatedName(name)) = project(MsvcMetadataError::UnterminatedName {
            address,
            maximum: 17,
        })
        .cause
        else {
            panic!("unterminated name required")
        };
        assert_eq!((name.address, name.maximum_bytes), (address.get(), 17));
    }

    #[test]
    fn name_sources_preserve_encoding_positions_and_exact_text_invariants() {
        let address = VirtualAddress::new(0x0040_2080);
        let mut encoded = Vec::from("ok");
        encoded.push(0xff);
        let source = String::from_utf8(encoded).unwrap_err();
        let Some(Cause::NameEncoding(encoding)) =
            project(MsvcMetadataError::NameEncoding { address, source }).cause
        else {
            panic!("encoding source required")
        };
        assert_eq!(
            (
                encoding.address,
                encoding.valid_up_to,
                encoding.error_length
            ),
            (address.get(), 2, Some(1))
        );
        let label = "C++ type name";
        for (source, expected) in [
            (
                TextValueError::Empty {
                    label: label.into(),
                },
                wire::StaticTextFailure::STATIC_TEXT_FAILURE_EMPTY,
            ),
            (
                TextValueError::ControlCharacter {
                    label: label.into(),
                },
                wire::StaticTextFailure::STATIC_TEXT_FAILURE_CONTROL_CHARACTER,
            ),
            (
                TextValueError::SurroundingWhitespace {
                    label: label.into(),
                },
                wire::StaticTextFailure::STATIC_TEXT_FAILURE_SURROUNDING_WHITESPACE,
            ),
            (
                TextValueError::TooLong {
                    label: label.into(),
                    max_bytes: 8,
                    actual_bytes: 9,
                },
                wire::StaticTextFailure::STATIC_TEXT_FAILURE_TOO_LONG,
            ),
        ] {
            let Some(Cause::NameValue(value)) =
                project(MsvcMetadataError::NameValue { address, source }).cause
            else {
                panic!("text source required")
            };
            assert_eq!(value.failure.as_known(), Some(expected));
            assert_eq!(value.label, label);
            if expected == wire::StaticTextFailure::STATIC_TEXT_FAILURE_TOO_LONG {
                assert_eq!(
                    (value.maximum_bytes, value.actual_bytes),
                    (Some(8), Some(9))
                );
            } else {
                assert_eq!((value.maximum_bytes, value.actual_bytes), (None, None));
            }
        }
    }
}
