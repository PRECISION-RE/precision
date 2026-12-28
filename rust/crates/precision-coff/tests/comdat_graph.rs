//! Complete original COMDAT chains, invalid relations and cumulative graph admission.

use object::pe;
use precision_coff::{
    CoffComdatError, CoffComdatIssue, CoffMaterial, CoffSectionIndex, qualify_comdat,
};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, CoffMaterial::resource_declarations())
}

fn material(sections: &[(u8, u16, bool)]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let count = u16::try_from(sections.len())?;
    let data_offset = 20 + 40 * u32::from(count);
    let symbols = data_offset + u32::from(count);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&pe::IMAGE_FILE_MACHINE_I386.0.to_le_bytes());
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&symbols.to_le_bytes());
    bytes.extend_from_slice(&(2 * u32::from(count)).to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    for (ordinal, (_, _, comdat)) in sections.iter().enumerate() {
        bytes.extend_from_slice(format!(".s{:06}", ordinal + 1).as_bytes());
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(&1_u32.to_le_bytes());
        bytes.extend_from_slice(&(data_offset + u32::try_from(ordinal)?).to_le_bytes());
        bytes.extend_from_slice(&[0; 12]);
        let flags = 0x4000_0040
            | if *comdat {
                pe::IMAGE_SCN_LNK_COMDAT.0
            } else {
                0
            };
        bytes.extend_from_slice(&flags.to_le_bytes());
    }
    bytes.extend(std::iter::repeat_n(0_u8, usize::from(count)));
    for (ordinal, (selection, parent, _)) in sections.iter().enumerate() {
        bytes.extend_from_slice(format!(".s{:06}", ordinal + 1).as_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&i16::try_from(ordinal + 1)?.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&[pe::IMAGE_SYM_CLASS_STATIC.0, 1]);
        bytes.extend_from_slice(&1_u32.to_le_bytes());
        bytes.extend_from_slice(&[0; 8]);
        bytes.extend_from_slice(&parent.to_le_bytes());
        bytes.extend_from_slice(&[*selection, 0]);
        bytes.extend_from_slice(&0_u16.to_le_bytes());
    }
    bytes.extend_from_slice(&4_u32.to_le_bytes());
    Ok(bytes)
}

fn symbol_position(bytes: &[u8], index: usize) -> Result<usize, Box<dyn std::error::Error>> {
    let pointer = u32::from_le_bytes(
        bytes
            .get(8..12)
            .ok_or("fixture header truncated")?
            .try_into()?,
    );
    Ok(usize::try_from(pointer)? + index * 18)
}

#[test]
fn complete_associative_chain_retains_noncode_contributions_and_original_material()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = material(&[(2, 0, true), (5, 1, true), (5, 2, true), (0, 0, false)])?;
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let original = CoffMaterial::parse(&bytes, &mut budget)?;
    let graph = qualify_comdat()
        .material(&original)
        .budget(&mut budget)
        .call()?;
    assert_eq!(graph.issues(), []);
    assert!(std::ptr::eq(graph.material(), &raw const original));
    assert_eq!(graph.sections().len(), 4);
    for index in 1..=3 {
        let node = &graph.sections()[&CoffSectionIndex::new(index)];
        assert_eq!(node.root(), Some(CoffSectionIndex::new(1)));
        assert_eq!(node.definitions().len(), 1);
        assert!(
            !node
                .section()
                .header
                .characteristics
                .get(object::LittleEndian)
                .contains(pe::IMAGE_SCN_MEM_EXECUTE)
        );
    }
    assert_eq!(
        graph.sections()[&CoffSectionIndex::new(3)].declared_parent(),
        Some(CoffSectionIndex::new(2))
    );
    assert_eq!(graph.sections()[&CoffSectionIndex::new(4)].root(), None);
    Ok(())
}

#[test]
fn complete_self_and_multi_section_cycles_do_not_hide_independent_roots()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = material(&[
        (5, 1, true),
        (5, 3, true),
        (5, 2, true),
        (5, 2, true),
        (2, 0, true),
    ])?;
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let original = CoffMaterial::parse(&bytes, &mut budget)?;
    let graph = qualify_comdat()
        .material(&original)
        .budget(&mut budget)
        .call()?;
    assert!(graph.issues().contains(&CoffComdatIssue::Cycle {
        sections: vec![CoffSectionIndex::new(1)]
    }));
    assert!(graph.issues().contains(&CoffComdatIssue::Cycle {
        sections: vec![CoffSectionIndex::new(2), CoffSectionIndex::new(3)]
    }));
    for index in 1..=4 {
        assert_eq!(graph.sections()[&CoffSectionIndex::new(index)].root(), None);
    }
    assert_eq!(
        graph.sections()[&CoffSectionIndex::new(5)].root(),
        Some(CoffSectionIndex::new(5))
    );
    Ok(())
}

#[test]
fn absent_and_non_comdat_parents_are_distinct_and_block_dependents()
-> Result<(), Box<dyn std::error::Error>> {
    for parent in [0, 7, 4] {
        let bytes = material(&[(2, 0, true), (5, parent, true), (5, 2, true), (0, 0, false)])?;
        let ctx = context(ResourceBounds::default());
        let mut budget = PassBudget::new(&ctx);
        let original = CoffMaterial::parse(&bytes, &mut budget)?;
        let graph = qualify_comdat()
            .material(&original)
            .budget(&mut budget)
            .call()?;
        let section = CoffSectionIndex::new(2);
        let parent = CoffSectionIndex::new(usize::from(parent));
        if parent.get() == 4 {
            assert!(
                graph
                    .issues()
                    .contains(&CoffComdatIssue::ParentNotComdat { section, parent })
            );
        } else {
            assert!(
                graph
                    .issues()
                    .contains(&CoffComdatIssue::ParentAbsent { section, parent })
            );
        }
        assert_eq!(graph.sections()[&section].declared_parent(), Some(parent));
        assert_eq!(graph.sections()[&section].root(), None);
        assert_eq!(graph.sections()[&CoffSectionIndex::new(3)].root(), None);
        assert_eq!(
            graph.sections()[&CoffSectionIndex::new(1)].root(),
            Some(CoffSectionIndex::new(1))
        );
    }
    Ok(())
}

#[test]
fn unknown_selection_and_missing_definition_do_not_become_roots()
-> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = material(&[(0xff, 0, true), (2, 0, true), (5, 1, true)])?;
    let second = symbol_position(&bytes, 2)?;
    bytes[second + 16] = pe::IMAGE_SYM_CLASS_EXTERNAL.0;
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let original = CoffMaterial::parse(&bytes, &mut budget)?;
    let graph = qualify_comdat()
        .material(&original)
        .budget(&mut budget)
        .call()?;
    assert!(graph.issues().contains(&CoffComdatIssue::UnknownSelection {
        section: CoffSectionIndex::new(1),
        selection: pe::ComdatSelection(0xff)
    }));
    assert!(
        graph
            .issues()
            .contains(&CoffComdatIssue::MissingDefinition {
                section: CoffSectionIndex::new(2)
            })
    );
    for node in graph.sections().values() {
        assert_eq!(node.root(), None);
    }
    assert_eq!(
        graph.sections()[&CoffSectionIndex::new(1)].definitions()[0]
            .auxiliary()
            .selection,
        pe::ComdatSelection(0xff)
    );
    Ok(())
}

#[test]
fn duplicate_and_unplaced_definitions_remain_original_records()
-> Result<(), Box<dyn std::error::Error>> {
    for owner in [1_i16, 7] {
        let mut bytes = material(&[(2, 0, true), (2, 0, true)])?;
        let second = symbol_position(&bytes, 2)?;
        bytes[second + 12..second + 14].copy_from_slice(&owner.to_le_bytes());
        let ctx = context(ResourceBounds::default());
        let mut budget = PassBudget::new(&ctx);
        let original = CoffMaterial::parse(&bytes, &mut budget)?;
        let graph = qualify_comdat()
            .material(&original)
            .budget(&mut budget)
            .call()?;
        if owner == 1 {
            assert!(
                graph
                    .issues()
                    .contains(&CoffComdatIssue::DuplicateDefinition {
                        section: CoffSectionIndex::new(1),
                        count: 2
                    })
            );
            assert_eq!(
                graph.sections()[&CoffSectionIndex::new(1)]
                    .definitions()
                    .len(),
                2
            );
            assert_eq!(graph.sections()[&CoffSectionIndex::new(1)].root(), None);
        } else {
            assert!(matches!(
                graph.issues().first(),
                Some(CoffComdatIssue::DefinitionSectionAbsent { .. })
            ));
            assert_eq!(graph.unplaced_definitions().len(), 1);
            assert_eq!(
                graph.unplaced_definitions()[0].original().section_number.0,
                i32::from(owner)
            );
        }
    }
    Ok(())
}

#[test]
fn section_name_value_and_first_symbol_requirements_are_checked_independently()
-> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = material(&[(2, 0, true), (2, 0, true)])?;
    let first = symbol_position(&bytes, 0)?;
    let second = symbol_position(&bytes, 2)?;
    bytes[first + 16] = pe::IMAGE_SYM_CLASS_EXTERNAL.0;
    bytes[second + 12..second + 14].copy_from_slice(&1_i16.to_le_bytes());
    bytes[second + 8..second + 12].copy_from_slice(&1_u32.to_le_bytes());
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let original = CoffMaterial::parse(&bytes, &mut budget)?;
    let graph = qualify_comdat()
        .material(&original)
        .budget(&mut budget)
        .call()?;
    let section = CoffSectionIndex::new(1);
    assert!(graph.issues().iter().any(|issue| matches!(issue, CoffComdatIssue::DefinitionName { section: actual, .. } if *actual == section)));
    assert!(graph.issues().iter().any(|issue| matches!(issue, CoffComdatIssue::DefinitionValue { section: actual, value: 1, .. } if *actual == section)));
    assert!(graph.issues().iter().any(|issue| matches!(issue, CoffComdatIssue::DefinitionOrder { section: actual, .. } if *actual == section)));
    assert_eq!(graph.sections()[&section].root(), None);
    Ok(())
}

#[test]
fn non_comdat_selection_cannot_qualify_an_association_root()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = material(&[(2, 0, true), (5, 1, false)])?;
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let original = CoffMaterial::parse(&bytes, &mut budget)?;
    let graph = qualify_comdat()
        .material(&original)
        .budget(&mut budget)
        .call()?;
    assert!(
        graph
            .issues()
            .contains(&CoffComdatIssue::UnexpectedSelection {
                section: CoffSectionIndex::new(2),
                selection: pe::IMAGE_COMDAT_SELECT_ASSOCIATIVE
            })
    );
    assert_eq!(graph.sections()[&CoffSectionIndex::new(2)].root(), None);
    Ok(())
}

#[test]
fn original_graph_queue_memory_deadline_and_source_error_are_preserved()
-> Result<(), Box<dyn std::error::Error>> {
    let bytes = material(&[(2, 0, true), (2, 0, true)])?;
    let ctx = context(ResourceBounds::default());
    let original = CoffMaterial::parse(&bytes, &mut PassBudget::new(&ctx))?;
    for bounds in [
        ResourceBounds::builder().queue_length(1).build(),
        ResourceBounds::builder().pass_memory_bytes(1).build(),
        ResourceBounds::builder().pass_time_budget_ms(0).build(),
    ] {
        let ctx = context(bounds);
        let error = qualify_comdat()
            .material(&original)
            .budget(&mut PassBudget::new(&ctx))
            .call()
            .unwrap_err();
        assert!(matches!(error, CoffComdatError::Budget(_)));
        assert!(std::error::Error::source(&error).is_some());
    }
    let tight = context(ResourceBounds::builder().entry_count(1).build());
    let mut spent = PassBudget::new(&tight);
    spent.charge::<u8>(0)?;
    let refusal = qualify_comdat()
        .material(&original)
        .budget(&mut spent)
        .call()
        .unwrap_err();
    assert!(matches!(refusal, CoffComdatError::Budget(_)));
    let mut bytes = material(&[(2, 0, true)])?;
    bytes[20..28].copy_from_slice(b"/999999\0");
    let mut budget = PassBudget::new(&ctx);
    let original = CoffMaterial::parse(&bytes, &mut budget)?;
    let error = qualify_comdat()
        .material(&original)
        .budget(&mut budget)
        .call()
        .unwrap_err();
    assert!(matches!(error, CoffComdatError::Source(_)));
    assert!(std::error::Error::source(&error).is_some());
    Ok(())
}
