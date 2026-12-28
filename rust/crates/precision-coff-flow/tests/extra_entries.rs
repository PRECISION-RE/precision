//! Extra entries of one owner start traversals of their own in the same section, alongside the primary entry.

mod support;

use std::collections::BTreeSet;

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffSectionOffset};
use precision_coff_flow::walk_coff_section;
use precision_decoder_iced_x86::IcedDecoder;
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;

use support::{context, object};

/// Opcode of `nop`, a one-byte instruction that falls through.
const NOP: u8 = 0x90;
/// Opcode of `ret`, a one-byte return.
const RET: u8 = 0xc3;
/// Section offset of the second region, which only an extra entry reaches.
const SECOND_REGION: u32 = 8;

#[test]
fn an_extra_entry_starts_a_second_traversal_in_the_section() {
    let mut code = vec![NOP, RET];
    code.resize(SECOND_REGION as usize, NOP);
    code.extend_from_slice(&[NOP, RET]);
    let bytes = object(&code, &[]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let material = CoffMaterial::parse(&bytes, &mut budget).unwrap();

    let alone = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .budget(&mut budget)
        .call()
        .unwrap();
    let with_extra = walk_coff_section()
        .material(&material)
        .decoder(&IcedDecoder)
        .section(SectionIndex(1))
        .entry(CoffSectionOffset::new(0))
        .extra_entries(BTreeSet::from([CoffSectionOffset::new(SECOND_REGION)]))
        .budget(&mut budget)
        .call()
        .unwrap();

    let offsets = |flow: &precision_coff_flow::CoffRootedFlow<'_, '_, '_>| {
        flow.instructions
            .keys()
            .map(|offset| offset.get())
            .collect::<Vec<_>>()
    };
    assert_eq!(offsets(&alone), [0, 1]);
    assert_eq!(
        offsets(&with_extra),
        [0, 1, SECOND_REGION, SECOND_REGION + 1]
    );
    assert!(with_extra.refused.is_empty());
}
