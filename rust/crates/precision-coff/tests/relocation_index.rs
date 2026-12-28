//! Positional relocation index: duplicates at a start, half-open overlap queries and field exclusions.

use std::error::Error;

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffRelocationIndex, CoffRelocationRecord};
use precision_pass_host::PassBudget;

mod support;

use support::{context, object, section};

const DIR16: u16 = 0x0001;
const ABSOLUTE: u16 = 0x0000;

/// The original relocation records of section one, in table order.
fn records_of(bytes: &[u8]) -> Result<Vec<CoffRelocationRecord<'_>>, Box<dyn Error>> {
    let ctx = context();
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(bytes, &mut budget)?;
    let mut cursor = material
        .relocations(SectionIndex(1), &mut budget)?
        .ok_or("section one has no relocation table")?;
    let mut records = Vec::new();
    while let Some(record) = cursor.next_record(&mut budget)? {
        records.push(record);
    }
    Ok(records)
}

/// Section one with a four-byte field at 0 twice, an unsupported field at 2, and a no-write field at 4.
/// It also has a two-byte section field at 8 and a four-byte field at 12, in that table order.
fn fixture() -> Vec<u8> {
    object(
        &[
            section(
                0,
                &[0; 16],
                &[
                    (0, object::pe::IMAGE_REL_I386_DIR32.0, 0),
                    (0, object::pe::IMAGE_REL_I386_DIR32.0, 0),
                    (2, DIR16, 0),
                    (4, ABSOLUTE, 99),
                    (8, object::pe::IMAGE_REL_I386_SECTION.0, 0),
                    (12, object::pe::IMAGE_REL_I386_DIR32.0, 0),
                ],
            ),
            section(0, &[0; 4], &[]),
        ],
        &[(2, 0)],
    )
}

fn ordinals<'a>(records: impl Iterator<Item = &'a CoffRelocationRecord<'a>>) -> Vec<usize> {
    records.map(|record| record.ordinal).collect()
}

#[test]
fn records_at_one_start_keep_every_duplicate_in_table_order() -> Result<(), Box<dyn Error>> {
    let bytes = fixture();
    let records = records_of(&bytes)?;
    let index = CoffRelocationIndex::new(&records);

    assert_eq!(
        index
            .at(0)
            .iter()
            .map(|record| record.ordinal)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert!(index.at(1).is_empty());
    Ok(())
}

#[test]
fn unsupported_fields_are_indexed_by_start_but_never_overlap_a_query() -> Result<(), Box<dyn Error>>
{
    let bytes = fixture();
    let records = records_of(&bytes)?;
    let index = CoffRelocationIndex::new(&records);

    assert_eq!(index.at(2).len(), 1);
    assert!(!ordinals(index.overlapping(0, 16)).contains(&2));
    Ok(())
}

#[test]
fn no_write_fields_are_neither_indexed_nor_overlapping() -> Result<(), Box<dyn Error>> {
    let bytes = fixture();
    let records = records_of(&bytes)?;
    let index = CoffRelocationIndex::new(&records);

    assert!(index.at(4).is_empty());
    assert!(!ordinals(index.overlapping(0, 16)).contains(&3));
    Ok(())
}

#[test]
fn overlap_is_the_half_open_intersection_of_each_encoded_field() -> Result<(), Box<dyn Error>> {
    let bytes = fixture();
    let records = records_of(&bytes)?;
    let index = CoffRelocationIndex::new(&records);

    assert_eq!(ordinals(index.overlapping(3, 4)), vec![0, 1]);
    assert_eq!(ordinals(index.overlapping(4, 8)), Vec::<usize>::new());
    assert_eq!(ordinals(index.overlapping(9, 13)), vec![4, 5]);
    assert_eq!(ordinals(index.overlapping(10, 12)), Vec::<usize>::new());
    Ok(())
}

#[test]
fn a_field_is_found_from_its_start_inside_the_widest_field_width() -> Result<(), Box<dyn Error>> {
    let bytes = fixture();
    let records = records_of(&bytes)?;
    let index = CoffRelocationIndex::new(&records);

    assert_eq!(ordinals(index.overlapping(15, 16)), vec![5]);
    assert_eq!(ordinals(index.overlapping(16, 20)), Vec::<usize>::new());
    Ok(())
}
