//! The canonical form of an entity file: what the codec writes, what it reads back and what it refuses.

use precision_claims::{Claim, SourceClass};
use precision_project_format::{EntityFile, EntityFileError, RecordError};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use proptest::prelude::*;

use crate::common::{element, entity_with, name_claim, numbered_claim};

fn bounds() -> ResourceBounds {
    ResourceBounds::default()
}

#[test]
fn human_resolution_metadata_round_trips_and_preserves_every_original_canonical_line() {
    use precision_claims::{ClaimContent, ClaimDecision, Policy, resolve};
    let originals = [
        name_claim(1, "first", SourceClass::HumanDecision, "alice"),
        name_claim(1, "second", SourceClass::HumanDecision, "bob"),
    ];
    let before = EntityFile::builder()
        .element(element(1))
        .claims(originals.clone())
        .build()
        .unwrap();
    let policy = Policy::default();
    let inputs = [crate::common::input()];
    let resolution = resolve(&originals, &policy, &inputs);
    let conflict = &resolution.conflicts()[0];
    let decision = ClaimDecision::builder()
        .conflict(conflict.id())
        .predecessors(conflict.claims().to_vec())
        .build()
        .unwrap();
    let template = name_claim(1, "chosen", SourceClass::HumanDecision, "reviewer");
    let content = template.content();
    let chosen = Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(content.element())
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .decision(decision)
            .build()
            .unwrap(),
    );
    let after = EntityFile::builder()
        .element(element(1))
        .claims(originals.into_iter().chain([chosen.clone()]))
        .build()
        .unwrap();
    let bytes = after.to_bytes_bounded(&bounds()).unwrap();
    let parsed = EntityFile::parse(element(1), &bytes, &bounds()).unwrap();
    assert_eq!(parsed, after);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    for original in lines(&before) {
        assert!(lines(&parsed).contains(&original));
    }
    assert_eq!(
        parsed.get(&chosen.id()).unwrap().content().decision(),
        chosen.content().decision()
    );
    assert_eq!(resolve(parsed.claims(), &policy, &inputs).conflicts(), []);
}

#[test]
fn independent_type_claims_round_trip_without_an_input_or_address() {
    use precision_claims::{ClaimContent, Element};
    let type_id: precision_types::TypeId = "ab".repeat(32).parse().unwrap();
    let subject = Element::Type { type_id };
    let original = name_claim(0x1000, "Node", SourceClass::HumanDecision, "operator");
    let content = original.content();
    let claim = Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(subject)
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .build()
            .unwrap(),
    );
    let file = EntityFile::builder()
        .element(subject)
        .claims([claim.clone()])
        .build()
        .unwrap();
    let bytes = file.to_bytes().unwrap();
    assert_eq!(
        file.path().relative_path(),
        format!("precision/types/{type_id}.jsonl")
    );
    let parsed = EntityFile::parse(subject, &bytes, &bounds()).unwrap();
    assert_eq!(parsed.claims(), [claim]);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    assert_eq!(parsed.element().input(), None);
    assert_eq!(parsed.element().address(), None);
    assert_eq!(parsed.claims()[0].content().anchor(), None);
    assert!(EntityFile::parse(element(0x1000), &bytes, &bounds()).is_err());
}

fn parse(address: u64, bytes: &[u8]) -> Result<EntityFile, EntityFileError> {
    EntityFile::parse(element(address), bytes, &bounds())
}

fn lines(file: &EntityFile) -> Vec<Vec<u8>> {
    file.to_bytes()
        .unwrap()
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

fn join(lines: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in lines {
        bytes.extend_from_slice(line);
        bytes.push(b'\n');
    }
    bytes
}

#[test]
fn a_file_is_one_canonical_record_per_line_sorted_by_claim_identifier() {
    let file = entity_with(0x1000, 5);
    let bytes = file.to_bytes().unwrap();
    assert!(bytes.ends_with(b"\n"));
    let records = lines(&file);
    assert_eq!(records.len(), 5);
    let ids: Vec<String> = file
        .claims()
        .iter()
        .map(|claim| claim.id().to_string())
        .collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted);
    for (record, id) in records.iter().zip(&ids) {
        let text = String::from_utf8(record.clone()).unwrap();
        assert!(text.starts_with("{\"content\":"), "{text}");
        assert!(text.contains(&format!("\"id\":\"{id}\"")), "{text}");
        assert!(!text.contains(' '), "{text}");
    }
}

#[test]
fn reading_a_written_file_gives_the_same_file_and_writing_it_again_gives_the_same_bytes() {
    let file = entity_with(0x1000, 8);
    let bytes = file.to_bytes().unwrap();
    let read = parse(0x1000, &bytes).unwrap();
    assert_eq!(read, file);
    assert_eq!(read.to_bytes().unwrap(), bytes);
}

#[test]
fn a_file_without_claims_has_no_bytes() {
    let empty = EntityFile::empty(element(0x1000));
    assert_eq!(empty.to_bytes().unwrap(), Vec::<u8>::new());
    assert!(matches!(parse(0x1000, b""), Err(EntityFileError::Empty)));
}

#[test]
fn a_claim_offered_twice_is_kept_once_and_stays_retracted() {
    let active = numbered_claim(0x1000, 0);
    let retracted = active.clone().retracted();
    for offered in [
        vec![active.clone(), retracted.clone()],
        vec![retracted.clone(), active.clone()],
    ] {
        let file = EntityFile::builder()
            .element(element(0x1000))
            .claims(offered)
            .build()
            .unwrap();
        assert_eq!(file.claims(), std::slice::from_ref(&retracted));
    }
}

#[test]
fn a_claim_about_another_element_is_refused() {
    let foreign = numbered_claim(0x2000, 0);
    assert!(matches!(
        EntityFile::builder()
            .element(element(0x1000))
            .claims([foreign])
            .build(),
        Err(EntityFileError::ForeignElement { line: 0, .. })
    ));
}

#[test]
fn a_hand_edited_record_is_refused_naming_its_line() {
    let file = entity_with(0x1000, 3);
    let mut records = lines(&file);
    records[1] = String::from_utf8(records[1].clone())
        .unwrap()
        .replace("name_", "NAME_")
        .into_bytes();
    let error = parse(0x1000, &join(&records)).unwrap_err();
    assert!(
        matches!(&error, EntityFileError::Record { line: 2, .. }),
        "{error:?}"
    );
}

#[test]
fn a_valid_record_in_another_spelling_is_refused_as_not_canonical() {
    let file = entity_with(0x1000, 2);
    let mut records = lines(&file);
    records[0] = String::from_utf8(records[0].clone())
        .unwrap()
        .replace(",\"id\"", ", \"id\"")
        .into_bytes();
    let error = parse(0x1000, &join(&records)).unwrap_err();
    assert!(matches!(
        &error,
        EntityFileError::Record {
            line: 1,
            source: RecordError::NotCanonical
        }
    ));
}

#[test]
fn windows_line_endings_are_refused() {
    let bytes = entity_with(0x1000, 2).to_bytes().unwrap();
    let crlf = String::from_utf8(bytes).unwrap().replace('\n', "\r\n");
    assert!(parse(0x1000, crlf.as_bytes()).is_err());
}

#[test]
fn a_truncated_file_is_refused() {
    let bytes = entity_with(0x1000, 2).to_bytes().unwrap();
    let without_newline = &bytes[..bytes.len() - 1];
    assert!(matches!(
        parse(0x1000, without_newline),
        Err(EntityFileError::MissingFinalNewline)
    ));
    let first_line = bytes.iter().position(|byte| *byte == b'\n').unwrap() + 1;
    let mut cut = bytes[..first_line + 20].to_vec();
    cut.push(b'\n');
    assert!(matches!(
        parse(0x1000, &cut),
        Err(EntityFileError::Record { line: 2, .. })
    ));
}

#[test]
fn a_blank_line_is_refused() {
    let file = entity_with(0x1000, 2);
    let mut records = lines(&file);
    records.insert(1, Vec::new());
    assert!(matches!(
        parse(0x1000, &join(&records)),
        Err(EntityFileError::BlankLine { line: 2 })
    ));
}

#[test]
fn records_out_of_order_or_repeated_are_refused() {
    let file = entity_with(0x1000, 3);
    let mut records = lines(&file);
    records.swap(0, 1);
    assert!(matches!(
        parse(0x1000, &join(&records)),
        Err(EntityFileError::OutOfOrder { line: 2, .. })
    ));
    let repeated = vec![records[1].clone(), records[1].clone()];
    assert!(matches!(
        parse(0x1000, &join(&repeated)),
        Err(EntityFileError::OutOfOrder { line: 2, .. })
    ));
}

#[test]
fn a_record_about_another_element_is_refused_naming_its_line() {
    let own = entity_with(0x1000, 1);
    let foreign = entity_with(0x2000, 1);
    let mut records = lines(&own);
    records.extend(lines(&foreign));
    let error = parse(0x1000, &join(&records)).unwrap_err();
    assert!(matches!(
        error,
        EntityFileError::ForeignElement { line: 2, .. }
    ));
}

#[test]
fn a_record_about_another_element_alone_is_refused_as_foreign() {
    let foreign = entity_with(0x2000, 1);
    assert!(matches!(
        parse(0x1000, &foreign.to_bytes().unwrap()),
        Err(EntityFileError::ForeignElement { line: 1, .. })
    ));
}

#[test]
fn a_file_over_the_size_bound_is_refused_naming_the_bound() {
    let bytes = entity_with(0x1000, 4).to_bytes().unwrap();
    let small = ResourceBounds::builder()
        .project_file_size_bytes(bytes.len() as u64 - 1)
        .build();
    let error = EntityFile::parse(element(0x1000), &bytes, &small).unwrap_err();
    assert!(matches!(
        error,
        EntityFileError::Bound(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectFileSize,
                ..
            }
        )
    ));
    assert!(EntityFile::parse(element(0x1000), &bytes, &bounds()).is_ok());
}

#[test]
fn a_record_over_the_record_size_bound_is_refused_naming_the_bound() {
    let bytes = entity_with(0x1000, 1).to_bytes().unwrap();
    let small = ResourceBounds::builder()
        .project_record_size_bytes(10)
        .build();
    assert!(matches!(
        EntityFile::parse(element(0x1000), &bytes, &small),
        Err(EntityFileError::Bound(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordSize,
                ..
            }
        ))
    ));
}

#[test]
fn a_file_with_more_records_than_the_count_bound_is_refused_naming_the_bound() {
    let bytes = entity_with(0x1000, 4).to_bytes().unwrap();
    let small = ResourceBounds::builder().project_record_count(3).build();
    assert!(matches!(
        EntityFile::parse(element(0x1000), &bytes, &small),
        Err(EntityFileError::Bound(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordCount,
                ..
            }
        ))
    ));
}

#[test]
fn a_claim_can_be_looked_up_by_identifier() {
    let file = entity_with(0x1000, 4);
    for claim in file.claims() {
        assert_eq!(file.get(&claim.id()), Some(claim));
    }
    let other = name_claim(0x1000, "absent", SourceClass::HumanDecision, "someone");
    assert_eq!(file.get(&other.id()), None);
}

fn arbitrary_claims() -> impl Strategy<Value = Vec<Claim>> {
    prop::collection::vec((0_usize..6, 0_usize..11, 0_usize..3, any::<bool>()), 0..12).prop_map(
        |specs| {
            specs
                .into_iter()
                .map(|(name, source, author, retract)| {
                    let claim = name_claim(
                        0x1000,
                        &format!("symbol_{name}"),
                        SourceClass::ALL[source],
                        &format!("author_{author}"),
                    );
                    if retract { claim.retracted() } else { claim }
                })
                .collect()
        },
    )
}

proptest! {
    #[test]
    fn every_file_the_codec_writes_reads_back_byte_identical(claims in arbitrary_claims()) {
        let file = EntityFile::builder().element(element(0x1000)).claims(claims).build().unwrap();
        let bytes = file.to_bytes().unwrap();
        if file.is_empty() {
            prop_assert!(bytes.is_empty());
        } else {
            let read = parse(0x1000, &bytes).unwrap();
            prop_assert_eq!(&read, &file);
            prop_assert_eq!(read.to_bytes().unwrap(), bytes);
        }
    }

    #[test]
    fn the_order_in_which_claims_are_offered_does_not_change_the_file(
        (claims, shuffled) in arbitrary_claims()
            .prop_flat_map(|claims| (Just(claims.clone()), Just(claims).prop_shuffle()))
    ) {
        let first = EntityFile::builder().element(element(0x1000)).claims(claims).build().unwrap();
        let second = EntityFile::builder().element(element(0x1000)).claims(shuffled).build().unwrap();
        prop_assert_eq!(first.to_bytes().unwrap(), second.to_bytes().unwrap());
    }
}

#[test]
fn return_assertions_survive_the_canonical_entity_codec_with_all_provenance() {
    use precision_claims::{ClaimContent, FactValue, ReturnBehavior};
    let template = name_claim(0x1000, "name", SourceClass::ImportedSource, "author");
    let content = template.content();
    let claims = [ReturnBehavior::Returns, ReturnBehavior::DoesNotReturn].map(|behavior| {
        Claim::new(
            ClaimContent::builder()
                .bounds(&precision_resource_bounds::ResourceBounds::default())
                .element(content.element())
                .value(FactValue::NoReturn { behavior })
                .source(content.source())
                .producer(content.producer().clone())
                .attribution(content.attribution().clone())
                .evidence(content.evidence())
                .build()
                .unwrap(),
        )
    });
    let file = EntityFile::builder()
        .element(element(0x1000))
        .claims(claims)
        .build()
        .unwrap();
    let bytes = file.to_bytes().unwrap();
    let parsed = parse(0x1000, &bytes).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    assert_eq!(parsed.claims().len(), 2);
}

#[test]
fn discontiguous_boundary_claims_survive_canonical_storage_with_provenance() {
    use precision_binary_model::{StageAddress, StageRange, VirtualAddress};
    use precision_claims::{ClaimContent, FactValue, FunctionBody};
    let template = name_claim(0x1000, "name", SourceClass::DebugInformation, "author");
    let content = template.content();
    let body = FunctionBody::new(vec![
        StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(0x1000)), 8).unwrap(),
        StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(0x2000)), 4).unwrap(),
    ])
    .unwrap();
    let claim = Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(content.element())
            .value(FactValue::FunctionBoundaries { body })
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .build()
            .unwrap(),
    );
    let file = EntityFile::builder()
        .element(element(0x1000))
        .claims([claim])
        .build()
        .unwrap();
    let bytes = file.to_bytes().unwrap();
    let parsed = parse(0x1000, &bytes).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
}

#[test]
fn canonical_storage_preserves_source_images_and_normalizes_matching_anchors() {
    use precision_binary_model::{ImageStage, InputIdentity};
    use precision_claims::{ClaimContent, ImageAnchor};
    let original = name_claim(0x1000, "name", SourceClass::DebugInformation, "author");
    let content = original.content();
    for source_anchor in [
        content.anchor().unwrap(),
        ImageAnchor::builder()
            .input(InputIdentity::of_content(b"another build"))
            .stage(ImageStage::RuntimeImage)
            .build(),
        ImageAnchor::builder()
            .input(content.element().input().unwrap())
            .stage(ImageStage::FileImage)
            .build(),
    ] {
        let anchored = Claim::new(
            ClaimContent::builder()
                .bounds(&precision_resource_bounds::ResourceBounds::default())
                .element(content.element())
                .value(content.value().clone())
                .source(content.source())
                .producer(content.producer().clone())
                .attribution(content.attribution().clone())
                .evidence(content.evidence())
                .anchor(source_anchor)
                .build()
                .unwrap(),
        );
        let file = EntityFile::builder()
            .element(element(0x1000))
            .claims([anchored.clone()])
            .build()
            .unwrap();
        let bytes = file.to_bytes().unwrap();
        let parsed = parse(0x1000, &bytes).unwrap();
        assert_eq!(parsed, file);
        assert_eq!(parsed.to_bytes().unwrap(), bytes);
        assert_eq!(parsed.claims()[0].content().anchor(), Some(source_anchor));
        if source_anchor.matches(content.element()) {
            assert_eq!(anchored, original);
            assert_eq!(
                bytes,
                EntityFile::builder()
                    .element(element(0x1000))
                    .claims([original.clone()])
                    .build()
                    .unwrap()
                    .to_bytes()
                    .unwrap()
            );
        } else {
            assert_ne!(anchored.id(), original.id());
        }
    }
}

#[test]
fn target_set_claims_survive_canonical_storage_with_extent_anchor_and_provenance() {
    use precision_binary_model::{StageAddress, VirtualAddress};
    use precision_claims::{ClaimContent, FactValue, SetAssertion, SetExtent};
    use std::collections::BTreeSet;
    let template = name_claim(0x1000, "name", SourceClass::BinaryDerivedProof, "author");
    let content = template.content();
    let claims = [SetExtent::Open, SetExtent::Closed].map(|extent| {
        Claim::new(
            ClaimContent::builder()
                .bounds(&precision_resource_bounds::ResourceBounds::default())
                .element(content.element())
                .value(FactValue::CallTargets {
                    targets: SetAssertion::builder()
                        .members(BTreeSet::from([
                            StageAddress::RuntimeImage(VirtualAddress::new(0x2000)),
                            StageAddress::RuntimeImage(VirtualAddress::new(0x3000)),
                        ]))
                        .extent(extent)
                        .build(),
                })
                .source(content.source())
                .producer(content.producer().clone())
                .attribution(content.attribution().clone())
                .evidence(content.evidence())
                .maybe_anchor(content.anchor())
                .build()
                .unwrap(),
        )
    });
    let file = EntityFile::builder()
        .element(element(0x1000))
        .claims(claims)
        .build()
        .unwrap();
    let bytes = file.to_bytes().unwrap();
    let parsed = parse(0x1000, &bytes).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
}

#[test]
fn typed_reference_additions_and_removals_round_trip_with_full_provenance() {
    use precision_binary_model::{StageAddress, VirtualAddress};
    use precision_claims::{
        ClaimContent, CrossReference, CrossReferenceKind, FactValue, Membership, ReferenceAssertion,
    };
    let template = name_claim(0x1000, "name", SourceClass::HumanDecision, "author");
    let content = template.content();
    let claims = CrossReferenceKind::ALL.into_iter().flat_map(|kind| {
        [Membership::Included, Membership::Excluded].map(move |membership| {
            Claim::new(
                ClaimContent::builder()
                    .bounds(&precision_resource_bounds::ResourceBounds::default())
                    .element(content.element())
                    .value(FactValue::CrossReferences {
                        assertion: ReferenceAssertion::builder()
                            .reference(
                                CrossReference::builder()
                                    .target(StageAddress::RuntimeImage(VirtualAddress::new(0x2000)))
                                    .kind(kind)
                                    .build(),
                            )
                            .membership(membership)
                            .build(),
                    })
                    .source(content.source())
                    .producer(content.producer().clone())
                    .attribution(content.attribution().clone())
                    .evidence(content.evidence())
                    .maybe_anchor(content.anchor())
                    .build()
                    .unwrap(),
            )
        })
    });
    let file = EntityFile::builder()
        .element(element(0x1000))
        .claims(claims)
        .build()
        .unwrap();
    let bytes = file.to_bytes().unwrap();
    let parsed = parse(0x1000, &bytes).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.claims().len(), 6);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
}

#[test]
fn switch_layouts_and_destination_extents_survive_canonical_storage() {
    use precision_binary_model::{ByteCount, StageAddress, StageRange, VirtualAddress};
    use precision_claims::{
        ClaimContent, FactValue, SetAssertion, SetExtent, SwitchEntryEncoding, SwitchLayout,
    };
    let template = name_claim(0x1000, "name", SourceClass::BinaryDerivedProof, "author");
    let content = template.content();
    let target = StageAddress::RuntimeImage(VirtualAddress::new(0x2000));
    let values = [
        FactValue::SwitchLayout {
            layout: SwitchLayout::builder()
                .storage(StageRange::new(target, 12).unwrap())
                .entry_size(ByteCount::new(4))
                .encoding(SwitchEntryEncoding::Relative { base: target })
                .build()
                .unwrap(),
        },
        FactValue::SwitchTargets {
            targets: SetAssertion::builder()
                .members(std::collections::BTreeSet::from([target]))
                .extent(SetExtent::Open)
                .build(),
        },
        FactValue::SwitchTargets {
            targets: SetAssertion::builder()
                .members(std::collections::BTreeSet::new())
                .extent(SetExtent::Closed)
                .build(),
        },
    ];
    let claims = values.into_iter().map(|value| {
        Claim::new(
            ClaimContent::builder()
                .bounds(&precision_resource_bounds::ResourceBounds::default())
                .element(content.element())
                .value(value)
                .source(content.source())
                .producer(content.producer().clone())
                .attribution(content.attribution().clone())
                .evidence(content.evidence())
                .maybe_anchor(content.anchor())
                .build()
                .unwrap(),
        )
    });
    let file = EntityFile::builder()
        .element(element(0x1000))
        .claims(claims)
        .build()
        .unwrap();
    let bytes = file.to_bytes().unwrap();
    let parsed = parse(0x1000, &bytes).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
}

#[test]
fn independent_convention_components_and_dependencies_survive_canonical_storage() {
    use precision_abi::{
        CallingConventionName, ParameterIndex, RegisterSlice, ReturnIndex, StorageLocation,
        StoragePiece, ValueStorage,
    };
    use precision_binary_model::{BitCount, ByteCount, X86Register, X86Register32};
    use precision_claims::{
        ClaimContent, ConventionAssertion, FactComponent, FactKey, FactKind, FactValue,
    };
    let template = name_claim(0x1000, "name", SourceClass::ImportedSource, "author");
    let content = template.content();
    let storage = ValueStorage::builder()
        .size(BitCount::new(64))
        .pieces(vec![
            StoragePiece::builder()
                .value_offset(BitCount::new(32))
                .location(StorageLocation::Register {
                    slice: RegisterSlice::builder()
                        .register(X86Register::General {
                            register: X86Register32::Ebx,
                        })
                        .offset(BitCount::new(0))
                        .size(BitCount::new(32))
                        .build()
                        .unwrap(),
                })
                .build(),
        ])
        .build()
        .unwrap();
    let values = [
        ConventionAssertion::Label {
            name: CallingConventionName::new("custom.registers").unwrap(),
        },
        ConventionAssertion::ParameterLocation {
            index: ParameterIndex::new(0),
            storage: storage.clone(),
        },
        ConventionAssertion::ParameterLocation {
            index: ParameterIndex::new(u32::MAX),
            storage: storage.clone(),
        },
        ConventionAssertion::ReturnLocation {
            index: ReturnIndex::new(0),
            storage,
        },
        ConventionAssertion::StackCleanup {
            bytes: ByteCount::new(0),
        },
    ];
    let dependency = FactKey::builder()
        .element(content.element())
        .kind(FactKind::CallingConvention)
        .build()
        .with_component(FactComponent::Return {
            index: ReturnIndex::new(1),
        });
    let claims = values.into_iter().map(|assertion| {
        Claim::new(
            ClaimContent::builder()
                .bounds(&precision_resource_bounds::ResourceBounds::default())
                .element(content.element())
                .value(FactValue::CallingConvention { assertion })
                .source(content.source())
                .producer(content.producer().clone())
                .attribution(content.attribution().clone())
                .evidence(content.evidence())
                .dependencies(vec![dependency])
                .build()
                .unwrap(),
        )
    });
    let file = EntityFile::builder()
        .element(content.element())
        .claims(claims)
        .build()
        .unwrap();
    let bytes = file.to_bytes().unwrap();
    let parsed = parse(0x1000, &bytes).unwrap();
    assert_eq!(parsed, file);
    assert_eq!(parsed.claims().len(), 5);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    assert!(
        parsed
            .claims()
            .iter()
            .all(|claim| claim.content().dependencies() == [dependency])
    );
}

#[test]
fn independent_type_properties_and_address_prototypes_have_canonical_claim_records() {
    use precision_binary_model::{BitCount, ElementCount};
    use precision_claims::{
        ClaimContent, DataTypeAssertion, Element, FactValue, PrototypeAssertion,
    };
    let template = super::common::name_claim(0x1000, "name", SourceClass::HumanDecision, "author");
    let original = template.content();
    for element in [
        original.element(),
        Element::Type {
            type_id: "01".repeat(32).parse().unwrap(),
        },
    ] {
        let assertions = [
            DataTypeAssertion::ObservedInteger {
                value: precision_types::IntegerValue::from_signed_bytes_be(&[0, 128]),
            },
            DataTypeAssertion::FieldObservedInteger {
                index: precision_types::FieldIndex::new(u32::MAX),
                value: precision_types::IntegerValue::from_signed_bytes_be(&[255, 127]),
            },
            DataTypeAssertion::Size {
                bits: BitCount::new(u64::MAX),
            },
            DataTypeAssertion::MinimumSize {
                bits: BitCount::new(0),
            },
            DataTypeAssertion::Prototype {
                assertion: PrototypeAssertion::ParameterCount {
                    count: ElementCount::new(u64::MAX),
                },
            },
        ];
        let claims = assertions.into_iter().map(|assertion| {
            Claim::new(
                ClaimContent::builder()
                    .bounds(&precision_resource_bounds::ResourceBounds::default())
                    .element(element)
                    .value(FactValue::DataType { assertion })
                    .source(original.source())
                    .producer(original.producer().clone())
                    .attribution(original.attribution().clone())
                    .evidence(original.evidence())
                    .build()
                    .unwrap(),
            )
        });
        let file = EntityFile::builder()
            .element(element)
            .claims(claims)
            .build()
            .unwrap();
        let bytes = file.to_bytes().unwrap();
        let parsed = EntityFile::parse(element, &bytes, &bounds()).unwrap();
        assert_eq!(parsed, file);
        assert_eq!(parsed.to_bytes().unwrap(), bytes);
        assert_eq!(parsed.claims().len(), 5);
    }
    let claim = Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(original.element())
            .value(FactValue::Prototype {
                assertion: PrototypeAssertion::ParameterCount {
                    count: ElementCount::new(0),
                },
            })
            .source(original.source())
            .producer(original.producer().clone())
            .attribution(original.attribution().clone())
            .evidence(original.evidence())
            .build()
            .unwrap(),
    );
    let file = EntityFile::builder()
        .element(original.element())
        .claims([claim])
        .build()
        .unwrap();
    let bytes = file.to_bytes().unwrap();
    assert_eq!(parse(0x1000, &bytes).unwrap(), file);
}

#[test]
fn two_copies_of_one_claim_with_different_decision_evidence_are_refused_not_last_wins() {
    use precision_binary_model::InputIdentity;
    use precision_claims::{
        ClaimContent, ClaimDecision, EvidenceAddress, EvidenceDigest, ExaminedAnalysis,
        ExaminedNamespaceEntry, ExaminedNamespaceReference, NamespaceId, Policy, RealisationDigest,
        resolve,
    };
    use precision_journal_model::{AnalysisRevision, Sequence};
    let originals = [
        name_claim(1, "first", SourceClass::HumanDecision, "alice"),
        name_claim(1, "second", SourceClass::HumanDecision, "bob"),
    ];
    let resolution = resolve(&originals, &Policy::default(), &[crate::common::input()]);
    let conflict = resolution.conflicts()[0].clone();
    let template = name_claim(1, "chosen", SourceClass::HumanDecision, "reviewer");
    let content = template.content();
    let revision = AnalysisRevision::builder()
        .canonical(Sequence::NONE)
        .derived(Sequence::NONE)
        .incarnation(InputIdentity::of_content(b"entity-store"))
        .view(InputIdentity::of_content(b"entity-view"))
        .build();
    let decided = |address: &[u8]| {
        let reference = ExaminedNamespaceReference::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(
                b"entity-namespace",
            )))
            .digest(EvidenceDigest::new(InputIdentity::of_content(
                b"entity-content",
            )))
            .realisation(RealisationDigest::new(InputIdentity::of_content(
                b"realisation",
            )))
            .read_revision(revision)
            .address(EvidenceAddress::new(InputIdentity::of_content(address)))
            .build();
        let analysis = ExaminedAnalysis::builder()
            .revision(revision)
            .namespaces(vec![ExaminedNamespaceEntry::Referenced(reference)])
            .build();
        let decision = ClaimDecision::builder()
            .conflict(conflict.id())
            .predecessors(conflict.claims().to_vec())
            .analysis(analysis)
            .build()
            .unwrap();
        Claim::new(
            ClaimContent::builder()
                .bounds(&precision_resource_bounds::ResourceBounds::default())
                .element(content.element())
                .value(content.value().clone())
                .source(content.source())
                .producer(content.producer().clone())
                .attribution(content.attribution().clone())
                .evidence(content.evidence())
                .decision(decision)
                .build()
                .unwrap(),
        )
    };
    let first = decided(b"evidence-a");
    let other = decided(b"evidence-b");
    assert_eq!(first.id(), other.id());
    assert!(matches!(
        EntityFile::builder()
            .element(element(1))
            .claims([first.clone(), other])
            .build(),
        Err(EntityFileError::ConflictingClaim { claim, .. }) if claim == first.id()
    ));
    let kept = EntityFile::builder()
        .element(element(1))
        .claims([first.clone(), first.clone()])
        .build()
        .unwrap();
    assert_eq!(kept.claims(), std::slice::from_ref(&first));
}
