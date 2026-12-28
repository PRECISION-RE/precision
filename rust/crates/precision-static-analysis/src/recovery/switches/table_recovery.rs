use std::collections::{BTreeMap, BTreeSet};

use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodedInstruction, SwitchInstruction, X86Register32};
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use super::super::{flow_facts::FlowFacts, seeds::Seeds};
use super::{
    BranchSources,
    index_bound_search::IndexBoundSearch,
    register_origins::{CaseSources, RegisterOrigins},
    table_slots::TableSlots,
};
use crate::{JumpTable, JumpTableEntry};

/// Recovers the address tables of the indexed jumps whose index every path bounds.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub(in crate::recovery) struct TableRecovery<'a> {
    image: &'a LoadedImage,
    bytes: &'a [u8],
    instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
    seeds: &'a Seeds,
    branch_sources: &'a BranchSources,
    #[builder(default)]
    flow_facts: FlowFacts<'a>,
}

/// A bounded dispatch through independent functions must stay distinct from an unresolved switch.
#[derive(Debug)]
enum Resolution {
    Unresolved,
    Functions,
    Cases(JumpTable),
}

impl TableRecovery<'_> {
    /// Adds the tables of the dispatches that have none yet, by the address of the dispatch.
    ///
    /// The cases of a table are paths to the dispatches after them, so the recovery repeats while it finds tables.
    pub(in crate::recovery) fn extend(
        &self,
        tables: &mut BTreeMap<VirtualAddress, JumpTable>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        let dispatches = self.dispatches(budget)?;
        loop {
            let cases = case_sources(tables, budget)?;
            let known = tables.len();
            for jump in &dispatches.jumps {
                if !tables.contains_key(&jump.address)
                    && let Resolution::Cases(recovered) =
                        self.table(jump, &dispatches, &cases, budget)?
                {
                    tables.insert(jump.address, recovered);
                }
            }
            if tables.len() == known {
                return Ok(());
            }
        }
    }

    /// Proves each table again among the paths all the others add.
    ///
    /// A table that fails is dropped, and one that a jump found later makes shorter is replaced.
    /// Returns the jumps through function tables under the same evidence as the settled switches.
    pub(in crate::recovery) fn settle(
        &self,
        tables: &mut BTreeMap<VirtualAddress, JumpTable>,
        budget: &mut PassBudget<'_>,
    ) -> Result<BTreeSet<VirtualAddress>, PassStop> {
        let dispatches = self.dispatches(budget)?;
        loop {
            let cases = case_sources(tables, budget)?;
            let mut changed = Vec::new();
            let mut functions = BTreeSet::new();
            for jump in &dispatches.jumps {
                let proven = match self.table(jump, &dispatches, &cases, budget)? {
                    Resolution::Unresolved => None,
                    Resolution::Functions => {
                        budget.charge_storage::<VirtualAddress>(0)?;
                        functions.insert(jump.address);
                        None
                    }
                    Resolution::Cases(table) => Some(table),
                };
                if let Some(known) = tables.get(&jump.address)
                    && proven.as_ref() != Some(known)
                {
                    // Only a shorter table replaces a known one, so the repetition ends.
                    let shorter =
                        proven.filter(|proven| proven.entries.len() < known.entries.len());
                    changed.push((jump.address, shorter));
                }
            }
            if changed.is_empty() {
                return Ok(functions);
            }
            for (dispatch, shorter) in changed {
                match shorter {
                    Some(table) => tables.insert(dispatch, table),
                    None => tables.remove(&dispatch),
                };
            }
        }
    }

    /// Whether most of the targets are functions by evidence that the table does not give.
    ///
    /// A function that ends in a call through a table of functions jumps to one of them.
    fn are_functions(
        &self,
        entries: &[JumpTableEntry],
        budget: &mut PassBudget<'_>,
    ) -> Result<bool, PassStop> {
        let mut targets = BTreeSet::new();
        let mut functions = 0;
        for entry in entries {
            budget.checkpoint()?;
            if targets.contains(&entry.target) {
                continue;
            }
            budget.charge_storage::<VirtualAddress>(0)?;
            targets.insert(entry.target);
            if self.seeds.get(&entry.target).is_some_and(|evidence| {
                evidence
                    .iter()
                    .any(|evidence| !evidence.origin.rests_on_its_code())
            }) {
                functions += 1;
            }
        }
        Ok(functions > targets.len() / 2)
    }

    /// Every indexed jump with its index register and the address of its table.
    fn dispatches(&self, budget: &mut PassBudget<'_>) -> Result<Dispatches, PassStop> {
        let mut dispatches = Dispatches::default();
        for (&dispatch, instruction) in self.instructions {
            budget.checkpoint()?;
            if let Some(SwitchInstruction::Dispatch { index, table }) =
                instruction.switch_instruction()
            {
                budget.charge_storage::<(IndexedJump, VirtualAddress)>(0)?;
                dispatches.table_starts.insert(table);
                dispatches.jumps.push(IndexedJump {
                    address: dispatch,
                    index,
                    table,
                });
            }
        }
        Ok(dispatches)
    }

    /// One table under a proven bound; a case that enters its own path proves nothing.
    fn table(
        &self,
        jump: &IndexedJump,
        dispatches: &Dispatches,
        case_sources: &CaseSources,
        budget: &mut PassBudget<'_>,
    ) -> Result<Resolution, PassStop> {
        let search = IndexBoundSearch {
            origins: RegisterOrigins::builder()
                .instructions(self.instructions)
                .seeds(self.seeds)
                .branch_sources(self.branch_sources)
                .case_sources(case_sources)
                .flow_facts(self.flow_facts)
                .build(),
            image: self.image,
            bytes: self.bytes,
        };
        let Some(proven) = search.prove(jump.address, jump.index, budget)? else {
            return Ok(Resolution::Unresolved);
        };
        let slots = TableSlots::builder()
            .image(self.image)
            .bytes(self.bytes)
            .instructions(self.instructions)
            .table_starts(&dispatches.table_starts)
            .build();
        let Some(entries) = slots.read(jump.table, &proven, budget)? else {
            return Ok(Resolution::Unresolved);
        };
        if entries
            .iter()
            .any(|entry| proven.path.contains(&entry.target))
        {
            return Ok(Resolution::Unresolved);
        }
        if self.are_functions(&entries, budget)? {
            return Ok(Resolution::Functions);
        }
        budget.charge::<JumpTable>(0)?;
        Ok(Resolution::Cases(
            JumpTable::builder()
                .dispatch(jump.address)
                .bound(proven.bound)
                .index_register(proven.register)
                .maybe_index_table(proven.index_table)
                .entries(entries)
                .build(),
        ))
    }
}

/// One jump through a table of addresses.
#[derive(Debug, Clone, Copy)]
struct IndexedJump {
    address: VirtualAddress,
    index: X86Register32,
    table: VirtualAddress,
}

/// The indexed jumps of the decoded code.
#[derive(Debug, Default)]
struct Dispatches {
    jumps: Vec<IndexedJump>,
    /// First slot of the table of each jump.
    table_starts: BTreeSet<VirtualAddress>,
}

/// Dispatches of `tables` by case.
fn case_sources(
    tables: &BTreeMap<VirtualAddress, JumpTable>,
    budget: &mut PassBudget<'_>,
) -> Result<CaseSources, PassStop> {
    let mut sources = CaseSources::new();
    for table in tables.values() {
        for entry in &table.entries {
            budget.checkpoint()?;
            sources
                .entry(entry.target)
                .or_default()
                .insert(table.dispatch);
        }
    }
    Ok(sources)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        reason = "synthetic instruction fixtures"
    )]
    use super::*;
    use precision_decoder::Decoder;
    use precision_decoder_iced_x86::IcedDecoder;
    use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, switch_image};
    use precision_loader::Loader;
    use precision_loader_object::ObjectLoader;
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn table_traversal_itself_obeys_memory_entry_and_deadline_bounds() {
        let bytes = switch_image();
        let image = ObjectLoader
            .load(&bytes, &ResourceBounds::default())
            .unwrap();
        let instructions = [0, 3, 5]
            .into_iter()
            .map(|offset| {
                let address = VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS + offset);
                (
                    address,
                    IcedDecoder
                        .decode(&bytes[0x200 + usize::try_from(offset).unwrap()..], address)
                        .unwrap(),
                )
            })
            .collect();
        let seeds = Seeds::new();
        let branch_sources = BranchSources::default();
        let recovery = TableRecovery::builder()
            .image(&image)
            .bytes(&bytes)
            .instructions(&instructions)
            .seeds(&seeds)
            .branch_sources(&branch_sources)
            .build();
        let recover = |bounds| {
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            let mut tables = BTreeMap::new();
            let mut budget = PassBudget::new(&context);
            recovery.extend(&mut tables, &mut budget)?;
            recovery.settle(&mut tables, &mut budget)?;
            Ok::<_, PassStop>(tables)
        };
        assert_eq!(recover(ResourceBounds::default()).unwrap().len(), 1);
        for bounds in [
            ResourceBounds::builder().entry_count(1).build(),
            ResourceBounds::builder().pass_memory_bytes(0).build(),
            ResourceBounds::builder().pass_time_budget_ms(0).build(),
        ] {
            assert!(recover(bounds).is_err());
        }
    }
}
