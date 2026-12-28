//! The mapping of the image to the wire keeps presence, oneofs and nested collections, and survives both codecs.
//!
//! The image below is built by hand so that every optional field is present in one section and absent in another,
//! and both arms of each oneof occur.

use crate::support::{address, mapping_claim, survives};
use precision_api::{AnalysisMapping, ElementMapping};
use precision_binary_model::{
    AddressRange, FileOffset, InputIdentity, RelativeVirtualAddress, StageAddress, StageMapping,
};
use precision_claims::Element;
use precision_contract::precision::analysis::v1 as wire;
use precision_contract::precision::analysis::v1::__buffa::oneof::{
    exported_symbol, imported_symbol,
};
use precision_loader::{
    ExportTable, ExportTarget, ExportedSymbol, ImportKind, ImportedModule, ImportedSymbol,
    LoadConfiguration, LoadConfigurationField, LoadConfigurationValue, LoadedImage, LoaderBudget,
    Machine, Relocation, RelocationKind, SafeSehTable, Section, SectionName, SectionPermissions,
    TlsDirectory,
};
use precision_resource_bounds::ResourceBounds;

fn section(
    name: &[u8],
    start: u64,
    file: Option<(u64, u64)>,
    permissions: SectionPermissions,
) -> Section {
    let bounds = ResourceBounds::default();
    let context =
        precision_fixtures::checked_pass_context(&bounds, LoaderBudget::resource_declarations());
    Section::builder()
        .name(SectionName::from_field(name, &LoaderBudget::new(&context)).unwrap())
        .runtime_range(
            AddressRange::builder()
                .start(address(start))
                .length(0x100)
                .build()
                .unwrap(),
        )
        .maybe_file_range(file.map(|(offset, length)| {
            AddressRange::builder()
                .start(FileOffset::new(offset))
                .length(length)
                .build()
                .unwrap()
        }))
        .permissions(permissions)
        .build()
}

fn image_sections() -> Vec<Section> {
    vec![
        section(
            b".text",
            0x0040_1000,
            Some((0x400, 0x200)),
            SectionPermissions::builder()
                .readable(true)
                .writable(false)
                .executable(true)
                .build(),
        ),
        section(
            b".bss",
            0x0040_2000,
            None,
            SectionPermissions::builder()
                .readable(true)
                .writable(true)
                .executable(false)
                .build(),
        ),
    ]
}

fn image() -> LoadedImage {
    LoadedImage::builder()
        .identity(InputIdentity::of_content(b"image"))
        .machine(Machine::Other(0x8664))
        .image_base(address(0x0040_0000))
        .entry_point(RelativeVirtualAddress::new(0x1000))
        .sections(image_sections())
        .mapping(StageMapping::new(Vec::new()).unwrap())
        .imports(vec![
            ImportedModule::builder()
                .name("KERNEL32.dll".to_owned())
                .symbols(vec![
                    ImportedSymbol::builder()
                        .kind(ImportKind::ByName {
                            hint: 7,
                            name: "ExitProcess".to_owned(),
                        })
                        .slot(address(0x0040_3000))
                        .build(),
                    ImportedSymbol::builder()
                        .kind(ImportKind::ByOrdinal(12))
                        .slot(address(0x0040_3004))
                        .build(),
                ])
                .build(),
        ])
        .exports(
            ExportTable::builder()
                .module_name("self.dll".to_owned())
                .ordinal_base(1)
                .symbols(vec![
                    ExportedSymbol::builder()
                        .ordinal(1)
                        .maybe_name(Some("Run".to_owned()))
                        .target(ExportTarget::Address(address(0x0040_1010)))
                        .build(),
                    ExportedSymbol::builder()
                        .ordinal(2)
                        .maybe_name(None)
                        .target(ExportTarget::Forwarder("OTHER.Entry".to_owned()))
                        .build(),
                ])
                .build(),
        )
        .relocations(vec![
            Relocation::builder()
                .address(address(0x0040_1004))
                .kind(RelocationKind::HighLow)
                .build(),
            Relocation::builder()
                .address(address(0x0040_1008))
                .kind(RelocationKind::Other(9))
                .build(),
        ])
        .tls(
            TlsDirectory::builder()
                .raw_data_start(address(0x0040_4000))
                .raw_data_end(address(0x0040_4010))
                .index_address(address(0x0040_4020))
                .zero_fill_size(8)
                .characteristics(0x0010_0000)
                .callbacks(vec![address(0x0040_1100), address(0x0040_1200)])
                .build(),
        )
        .load_configuration(
            LoadConfiguration::builder()
                .declared_size(0x40)
                .values(vec![
                    LoadConfigurationValue::builder()
                        .field(LoadConfigurationField::SecurityCookie)
                        .value(0x0040_5000)
                        .build(),
                ])
                .safe_seh_table(
                    SafeSehTable::builder()
                        .address(address(0x0040_6000))
                        .handlers(vec![
                            RelativeVirtualAddress::new(0x1300),
                            RelativeVirtualAddress::new(0x1400),
                        ])
                        .build(),
                )
                .build(),
        )
        .build()
}

#[test]
fn the_summary_of_a_load_keeps_the_machine_number_and_the_absolute_entry_point() {
    let response = AnalysisMapping::loaded(&image());

    assert_eq!(
        response.machine.as_known(),
        Some(wire::Machine::MACHINE_OTHER)
    );
    assert_eq!(response.other_machine, Some(0x8664));
    assert_eq!(response.entry_point, Some(0x0040_1000));
    assert_eq!(response.section_count, 2);
    assert_eq!(response.imported_module_count, 1);
    assert_eq!(response.relocation_count, 2);
    survives(&response);
}

#[test]
fn a_section_without_data_in_the_file_leaves_its_file_fields_absent() {
    let response = AnalysisMapping::sections(&image());

    assert_eq!(response.sections[0].file_offset, Some(0x400));
    assert_eq!(response.sections[0].file_length, Some(0x200));
    assert_eq!(response.sections[1].file_offset, None);
    assert_eq!(response.sections[1].file_length, None);
    assert!(response.sections[1].writable && !response.sections[1].executable);
    survives(&response);
}

#[test]
fn an_import_by_name_and_one_by_ordinal_fill_the_two_arms_of_the_oneof() {
    let response = AnalysisMapping::imports(&image());

    let symbols = &response.modules[0].symbols;
    assert_eq!(response.modules[0].name, "KERNEL32.dll");
    assert_eq!(
        symbols[0].kind,
        Some(imported_symbol::Kind::Name("ExitProcess".to_owned()))
    );
    assert_eq!(symbols[0].hint, Some(7));
    assert_eq!(symbols[1].kind, Some(imported_symbol::Kind::Ordinal(12)));
    assert_eq!(symbols[1].hint, None);
    assert_eq!(symbols[1].slot, 0x0040_3004);
    survives(&response);
}

#[test]
fn an_export_by_address_and_a_forwarder_fill_the_two_arms_of_the_oneof() {
    let response = AnalysisMapping::exports(&image());

    let table = response.table.as_option().unwrap();
    assert_eq!(table.module_name, "self.dll");
    assert_eq!(table.symbols[0].name.as_deref(), Some("Run"));
    assert_eq!(
        table.symbols[0].target,
        Some(exported_symbol::Target::Address(0x0040_1010))
    );
    assert_eq!(table.symbols[1].name, None);
    assert_eq!(
        table.symbols[1].target,
        Some(exported_symbol::Target::Forwarder("OTHER.Entry".to_owned()))
    );
    survives(&response);
}

#[test]
fn an_image_without_exports_leaves_the_table_unset() {
    let without = LoadedImage::builder()
        .identity(InputIdentity::of_content(b"bare"))
        .machine(Machine::I386)
        .image_base(address(0x0040_0000))
        .sections(Vec::new())
        .mapping(StageMapping::new(Vec::new()).unwrap())
        .imports(Vec::new())
        .relocations(Vec::new())
        .build();

    let response = AnalysisMapping::exports(&without);

    assert!(!response.table.is_set());
    assert!(!AnalysisMapping::tls(&without).directory.is_set());
    assert!(
        !AnalysisMapping::load_configuration(&without)
            .configuration
            .is_set()
    );
    assert_eq!(AnalysisMapping::loaded(&without).entry_point, None);
    survives(&response);
}

#[test]
fn a_relocation_of_another_kind_carries_its_number() {
    let response = AnalysisMapping::relocations(&image());

    assert_eq!(
        response.relocations[0].kind.as_known(),
        Some(wire::RelocationKind::RELOCATION_KIND_HIGH_LOW)
    );
    assert_eq!(response.relocations[0].other_kind, None);
    assert_eq!(
        response.relocations[1].kind.as_known(),
        Some(wire::RelocationKind::RELOCATION_KIND_OTHER)
    );
    assert_eq!(response.relocations[1].other_kind, Some(9));
    survives(&response);
}

#[test]
fn the_tls_callbacks_and_the_safe_handlers_keep_their_order() {
    let tls = AnalysisMapping::tls(&image());
    let configuration = AnalysisMapping::load_configuration(&image());

    let directory = tls.directory.as_option().unwrap();
    assert_eq!(directory.callbacks, [0x0040_1100, 0x0040_1200]);
    assert_eq!(directory.zero_fill_size, 8);
    let loaded = configuration.configuration.as_option().unwrap();
    assert_eq!(loaded.declared_size, 0x40);
    assert_eq!(
        loaded.values[0].field,
        LoadConfigurationField::SecurityCookie.name()
    );
    assert_eq!(loaded.values[0].value, 0x0040_5000);
    let safe = loaded.safe_seh_table.as_option().unwrap();
    assert_eq!(safe.address, 0x0040_6000);
    assert_eq!(safe.handlers, [0x1300, 0x1400]);
    survives(&tls);
    survives(&configuration);
}

#[test]
fn a_64_bit_value_is_written_as_a_decimal_string_in_json() {
    let response = AnalysisMapping::relocations(&image());

    let json = serde_json::to_value(&response).unwrap();

    assert_eq!(
        json["relocations"][0]["address"],
        serde_json::json!("4198404")
    );
}

#[test]
fn an_element_of_either_stage_survives_the_wire() {
    for stage_address in [
        StageAddress::FileImage(FileOffset::new(0x400)),
        StageAddress::RuntimeImage(address(0x0040_1000)),
    ] {
        let element = Element::new(InputIdentity::of_content(b"image"), stage_address);

        let reference = ElementMapping::reference(&element).unwrap();

        survives(&reference);
        assert_eq!(ElementMapping::element(&reference).unwrap(), element);
    }
}

#[test]
fn independent_type_conflicts_keep_a_type_subject_without_a_fabricated_address() {
    use precision_api::AnnotationMapping;
    use precision_claims::{
        ConflictRecord, FactValue, NameRole, Policy, SourceClass, SymbolName, resolve,
    };
    let type_id = "ab".repeat(32).parse().unwrap();
    let subject = Element::Type { type_id };
    let claims = ["Node", "RenamedNode"].map(|name| {
        mapping_claim(
            subject,
            FactValue::Name {
                name: SymbolName::new(name).unwrap(),
                role: NameRole::Primary,
            },
            SourceClass::HumanDecision,
        )
    });
    let result = resolve(&claims, &Policy::default(), &[]);
    let records: Vec<_> = result
        .conflicts()
        .iter()
        .cloned()
        .map(ConflictRecord::open)
        .collect();
    let response = AnnotationMapping::conflicts(&records);
    assert_eq!(response.conflicts.len(), 1);
    let conflict = &response.conflicts[0];
    assert!(conflict.element.as_option().is_none());
    assert_eq!(
        conflict.type_subject.as_option().unwrap().type_id,
        type_id.to_string()
    );
    assert!(conflict.member.as_option().is_none());
    assert_eq!(conflict.claims.len(), 2);
    assert_eq!(ElementMapping::reference(&subject), None);
    assert_eq!(
        ElementMapping::type_reference(&subject).unwrap().type_id,
        type_id.to_string()
    );
    survives(&response);
    let address = Element::new(
        InputIdentity::of_content(b"image"),
        StageAddress::RuntimeImage(address(0)),
    );
    assert!(ElementMapping::type_reference(&address).is_none());
}

#[test]
fn a_return_refutation_preserves_the_fact_kind_category_and_claims_on_the_wire() {
    use precision_api::AnnotationMapping;
    use precision_claims::{
        ConflictRecord, FactValue, Policy, ReturnBehavior, SourceClass, resolve,
    };
    use precision_contract::precision::annotation::v1 as annotation;
    let identity = InputIdentity::of_content(b"image");
    let element = Element::new(identity, StageAddress::RuntimeImage(address(0x1000)));
    let claims = [
        (ReturnBehavior::DoesNotReturn, SourceClass::DebugInformation),
        (ReturnBehavior::Returns, SourceClass::DynamicObservation),
    ]
    .map(|(behavior, source)| mapping_claim(element, FactValue::NoReturn { behavior }, source));
    let resolved = resolve(&claims, &Policy::default(), &[identity]);
    let records: Vec<_> = resolved
        .conflicts()
        .iter()
        .cloned()
        .map(ConflictRecord::open)
        .collect();
    let response = AnnotationMapping::conflicts(&records);
    let [conflict] = response.conflicts.as_slice() else {
        panic!("one refutation")
    };
    assert_eq!(
        conflict.kind.as_known(),
        Some(annotation::FactKind::FACT_KIND_NO_RETURN)
    );
    assert_eq!(
        conflict.category.as_known(),
        Some(annotation::ConflictCategory::CONFLICT_CATEGORY_REFUTATION)
    );
    assert!(!conflict.interrupts);
    let mut ids: Vec<_> = claims.iter().map(|claim| claim.id().to_string()).collect();
    ids.sort();
    assert_eq!(conflict.claims, ids);
    survives(&response);
}

#[test]
fn boundary_disagreement_preserves_fact_kind_and_claims_on_the_wire() {
    use precision_api::AnnotationMapping;
    use precision_binary_model::StageRange;
    use precision_claims::{ConflictRecord, FactValue, FunctionBody, Policy, SourceClass, resolve};
    use precision_contract::precision::annotation::v1 as annotation;
    let identity = InputIdentity::of_content(b"image");
    let entry = Element::new(identity, StageAddress::RuntimeImage(address(0x1000)));
    let claims = [8, 16].map(|length| {
        mapping_claim(
            entry,
            FactValue::FunctionBoundaries {
                body: FunctionBody::new(vec![
                    StageRange::new(entry.address().unwrap(), length).unwrap(),
                ])
                .unwrap(),
            },
            SourceClass::BinaryDerivedProof,
        )
    });
    let result = resolve(&claims, &Policy::default(), &[identity]);
    let records: Vec<_> = result
        .conflicts()
        .iter()
        .cloned()
        .map(ConflictRecord::open)
        .collect();
    let response = AnnotationMapping::conflicts(&records);
    let [conflict] = response.conflicts.as_slice() else {
        panic!("one boundary tie")
    };
    assert_eq!(
        conflict.kind.as_known(),
        Some(annotation::FactKind::FACT_KIND_FUNCTION_BOUNDARIES)
    );
    let mut ids: Vec<_> = claims.iter().map(|claim| claim.id().to_string()).collect();
    ids.sort();
    assert_eq!(conflict.claims, ids);
    survives(&response);
}

#[test]
fn overlap_constraints_preserve_all_entries_stages_bodies_and_support_on_the_wire() {
    use precision_api::AnnotationMapping;
    use precision_binary_model::StageRange;
    use precision_claims::{ConflictRecord, FactValue, FunctionBody, Policy, SourceClass, resolve};
    use precision_contract::precision::annotation::v1::{self as annotation, constraint_violation};
    for stage in [false, true] {
        let identity = InputIdentity::of_content(b"image");
        let position = |value| {
            if stage {
                StageAddress::RuntimeImage(address(value))
            } else {
                StageAddress::FileImage(FileOffset::new(value))
            }
        };
        let claims = [0x1000, 0x2000].map(|entry| {
            mapping_claim(
                Element::new(identity, position(entry)),
                FactValue::FunctionBoundaries {
                    body: FunctionBody::new(vec![
                        StageRange::new(position(entry), 8).unwrap(),
                        StageRange::new(position(0x3000), 4).unwrap(),
                    ])
                    .unwrap(),
                },
                SourceClass::HumanDecision,
            )
        });
        let result = resolve(&claims, &Policy::default(), &[identity]);
        let records: Vec<_> = result
            .conflicts()
            .iter()
            .cloned()
            .map(ConflictRecord::open)
            .collect();
        let response = AnnotationMapping::conflicts(&records);
        let [conflict] = response.conflicts.as_slice() else {
            panic!("one shared-tail constraint")
        };
        assert_eq!(
            conflict.category.as_known(),
            Some(annotation::ConflictCategory::CONFLICT_CATEGORY_CONSTRAINT_VIOLATION)
        );
        assert!(conflict.interrupts);
        let Some(constraint_violation::Evidence::FunctionOverlap(overlap)) =
            conflict.constraint.as_option().unwrap().evidence.as_ref()
        else {
            panic!("typed overlap evidence")
        };
        assert_eq!(overlap.functions.len(), 2);
        for (function, claim) in overlap.functions.iter().zip(&claims) {
            assert_eq!(
                ElementMapping::element(function.element.as_option().unwrap()).unwrap(),
                claim.content().element()
            );
            assert_eq!(function.claims, [claim.id().to_string()]);
            let ranges: Vec<_> = function
                .ranges
                .iter()
                .map(|range| (range.start, range.length))
                .collect();
            assert_eq!(
                ranges,
                [
                    (claim.content().element().address().unwrap().get(), 8),
                    (0x3000, 4)
                ]
            );
        }
        survives(&response);
    }
}

#[test]
fn target_conflicts_preserve_the_disputed_member_input_stage_and_evidence() {
    use precision_api::AnnotationMapping;
    use precision_binary_model::FileOffset;
    use precision_claims::{
        ConflictRecord, FactValue, Policy, SetAssertion, SetExtent, SourceClass, resolve,
    };
    use precision_contract::precision::annotation::v1 as annotation;
    use std::collections::BTreeSet;
    let identity = InputIdentity::of_content(b"image");
    for site in [
        StageAddress::FileImage(FileOffset::new(0x1000)),
        StageAddress::RuntimeImage(address(0x1000)),
    ] {
        let entry = Element::new(identity, site);
        let positions = match site {
            StageAddress::FileImage(_) => [
                StageAddress::FileImage(FileOffset::new(7)),
                StageAddress::FileImage(FileOffset::new(9)),
            ],
            StageAddress::RuntimeImage(_) => [
                StageAddress::RuntimeImage(address(7)),
                StageAddress::RuntimeImage(address(9)),
            ],
        };
        let claims = positions.map(|target| {
            mapping_claim(
                entry,
                FactValue::CallTargets {
                    targets: SetAssertion::builder()
                        .members(BTreeSet::from([target]))
                        .extent(SetExtent::Closed)
                        .build(),
                },
                SourceClass::BinaryDerivedProof,
            )
        });
        let resolution = resolve(&claims, &Policy::default(), &[identity]);
        let records: Vec<_> = resolution
            .conflicts()
            .iter()
            .cloned()
            .map(ConflictRecord::open)
            .collect();
        let response = AnnotationMapping::conflicts(&records);
        assert_eq!(response.conflicts.len(), 2);
        let mut projected = BTreeSet::new();
        for conflict in &response.conflicts {
            assert_eq!(
                conflict.kind.as_known(),
                Some(annotation::FactKind::FACT_KIND_CALL_TARGETS)
            );
            assert_eq!(
                ElementMapping::element(conflict.element.as_option().unwrap()).unwrap(),
                entry
            );
            let member = ElementMapping::element(conflict.member.as_option().unwrap()).unwrap();
            assert_eq!(member.input(), Some(identity));
            projected.insert(member.address().unwrap());
            let mut ids: Vec<_> = claims.iter().map(|claim| claim.id().to_string()).collect();
            ids.sort();
            assert_eq!(conflict.claims, ids);
        }
        assert_eq!(projected, BTreeSet::from(positions));
        survives(&response);
    }
}

#[test]
fn disputed_cross_references_preserve_kind_source_and_member_stage_over_both_codecs() {
    use precision_api::AnnotationMapping;
    use precision_binary_model::{FileOffset, InputIdentity, StageAddress};
    use precision_claims::{
        ConflictRecord, CrossReference, CrossReferenceKind, Element, FactValue, Membership, Policy,
        ReferenceAssertion, SourceClass, resolve,
    };
    use precision_contract::precision::annotation::v1 as annotation;
    let identity = InputIdentity::of_content(b"image");
    for site in [
        StageAddress::FileImage(FileOffset::new(0x1000)),
        StageAddress::RuntimeImage(address(0x1000)),
    ] {
        let entry = Element::new(identity, site);
        let target = match site {
            StageAddress::FileImage(_) => StageAddress::FileImage(FileOffset::new(7)),
            StageAddress::RuntimeImage(_) => StageAddress::RuntimeImage(address(7)),
        };
        let claims: Vec<_> = CrossReferenceKind::ALL
            .into_iter()
            .flat_map(|kind| {
                [Membership::Included, Membership::Excluded].map(move |membership| {
                    mapping_claim(
                        entry,
                        FactValue::CrossReferences {
                            assertion: ReferenceAssertion::builder()
                                .reference(
                                    CrossReference::builder().target(target).kind(kind).build(),
                                )
                                .membership(membership)
                                .build(),
                        },
                        SourceClass::HumanDecision,
                    )
                })
            })
            .collect();
        let resolution = resolve(&claims, &Policy::default(), &[identity]);
        let records: Vec<_> = resolution
            .conflicts()
            .iter()
            .cloned()
            .map(ConflictRecord::open)
            .collect();
        let response = AnnotationMapping::conflicts(&records);
        assert_eq!(response.conflicts.len(), 3);
        let mut kinds = std::collections::BTreeSet::new();
        for conflict in &response.conflicts {
            assert_eq!(
                conflict.kind.as_known(),
                Some(annotation::FactKind::FACT_KIND_CROSS_REFERENCES)
            );
            assert_eq!(
                ElementMapping::element(conflict.element.as_option().unwrap()).unwrap(),
                entry
            );
            assert_eq!(
                ElementMapping::element(conflict.member.as_option().unwrap()).unwrap(),
                Element::new(identity, target)
            );
            kinds.insert(conflict.reference_kind.unwrap().as_known().unwrap() as i32);
            assert_eq!(conflict.claims.len(), 2);
        }
        assert_eq!(kinds, std::collections::BTreeSet::from([1, 2, 3]));
        survives(&response);
    }
}

#[test]
fn switch_disagreements_preserve_layout_and_target_scope_over_both_codecs() {
    use precision_api::AnnotationMapping;
    use precision_binary_model::{ByteCount, FileOffset, InputIdentity, StageAddress, StageRange};
    use precision_claims::{
        ConflictRecord, Element, FactValue, Policy, SetAssertion, SetExtent, SourceClass,
        SwitchEntryEncoding, SwitchLayout, resolve,
    };
    use precision_contract::precision::annotation::v1 as annotation;
    let identity = InputIdentity::of_content(b"image");
    for dispatch in [
        StageAddress::FileImage(FileOffset::new(0x1000)),
        StageAddress::RuntimeImage(address(0x1000)),
    ] {
        let entry = Element::new(identity, dispatch);
        let target = match dispatch {
            StageAddress::FileImage(_) => StageAddress::FileImage(FileOffset::new(0x2000)),
            StageAddress::RuntimeImage(_) => StageAddress::RuntimeImage(address(0x2000)),
        };
        let mut claims: Vec<_> = [8, 12]
            .map(|length| {
                mapping_claim(
                    entry,
                    FactValue::SwitchLayout {
                        layout: SwitchLayout::builder()
                            .storage(StageRange::new(target, length).unwrap())
                            .entry_size(ByteCount::new(4))
                            .encoding(SwitchEntryEncoding::Absolute {})
                            .build()
                            .unwrap(),
                    },
                    SourceClass::HumanDecision,
                )
            })
            .to_vec();
        claims.extend([SetExtent::Open, SetExtent::Closed].map(|extent| {
            mapping_claim(
                entry,
                FactValue::SwitchTargets {
                    targets: SetAssertion::builder()
                        .members(if extent == SetExtent::Open {
                            std::collections::BTreeSet::from([target])
                        } else {
                            std::collections::BTreeSet::new()
                        })
                        .extent(extent)
                        .build(),
                },
                SourceClass::HumanDecision,
            )
        }));
        let resolution = resolve(&claims, &Policy::default(), &[identity]);
        let records: Vec<_> = resolution
            .conflicts()
            .iter()
            .cloned()
            .map(ConflictRecord::open)
            .collect();
        let response = AnnotationMapping::conflicts(&records);
        assert_eq!(response.conflicts.len(), 2);
        let layout = response
            .conflicts
            .iter()
            .find(|c| c.kind.as_known() == Some(annotation::FactKind::FACT_KIND_SWITCH_LAYOUT))
            .unwrap();
        assert!(layout.member.as_option().is_none());
        assert!(layout.reference_kind.is_none());
        let targets = response
            .conflicts
            .iter()
            .find(|c| c.kind.as_known() == Some(annotation::FactKind::FACT_KIND_SWITCH_TARGETS))
            .unwrap();
        assert_eq!(
            ElementMapping::element(targets.element.as_option().unwrap()).unwrap(),
            entry
        );
        assert_eq!(
            ElementMapping::element(targets.member.as_option().unwrap()).unwrap(),
            Element::new(identity, target)
        );
        assert!(targets.reference_kind.is_none());
        survives(&response);
    }
}
