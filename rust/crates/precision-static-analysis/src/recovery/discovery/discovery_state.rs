use super::super::{
    seeds::{self, Seeds},
    switches::BranchSources,
};
use crate::{JumpTable, SeedOrigin};
use bon::Builder;
use precision_binary_model::VirtualAddress;
use precision_decoder::DecodedInstruction;
use precision_pass_host::{PassBudget, PassStop};
use std::collections::{BTreeMap, BTreeSet};

/// Frontier and retained evidence of one recursive discovery run.
#[derive(Debug, Builder)]
pub(in crate::recovery) struct DiscoveryState {
    pub(in crate::recovery) seeds: Seeds,
    pub(in crate::recovery) queue: BTreeSet<VirtualAddress>,
    pub(in crate::recovery) declared_entries: BTreeSet<VirtualAddress>,
    #[builder(default)]
    pub(in crate::recovery) attempted: BTreeSet<VirtualAddress>,
    #[builder(default)]
    pub(in crate::recovery) instructions: BTreeMap<VirtualAddress, DecodedInstruction>,
    #[builder(default)]
    pub(in crate::recovery) branch_sources: BranchSources,
    /// Tables of the indexed jumps, by the address of the jump.
    #[builder(default)]
    pub(in crate::recovery) tables: BTreeMap<VirtualAddress, JumpTable>,
    /// Dispatches through proven function tables, separate from switches and unresolved jumps.
    #[builder(default)]
    pub(in crate::recovery) function_jumps: BTreeSet<VirtualAddress>,
    #[builder(default)]
    pub(in crate::recovery) diagnostics: Vec<crate::AnalysisDiagnostic>,
    #[builder(default)]
    pub(in crate::recovery) pattern_candidates: BTreeMap<VirtualAddress, crate::SeedEvidence>,
}

impl DiscoveryState {
    pub(in crate::recovery) fn admit_seed(
        &mut self,
        entry: VirtualAddress,
        evidence: crate::SeedEvidence,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        seeds::insert(
            &mut self.seeds,
            entry,
            evidence.origin,
            evidence.source,
            budget,
        )?;
        if !self.declared_entries.contains(&entry) {
            budget.charge::<VirtualAddress>(0)?;
            self.declared_entries.insert(entry);
        }
        Ok(())
    }

    /// Adds an address to the frontier once.
    pub(in crate::recovery) fn enqueue(
        &mut self,
        address: VirtualAddress,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        precision_pass_host::enqueue_once()
            .queue(&mut self.queue)
            .attempted(&self.attempted)
            .address(address)
            .budget(budget)
            .call()
    }

    /// Admits each entry with all its evidence, and puts the new ones on the frontier.
    pub(in crate::recovery) fn admit(
        &mut self,
        discovered: Seeds,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        for (entry, evidence) in discovered {
            for evidence in evidence {
                self.admit_seed(entry, evidence, budget)?;
            }
            self.enqueue(entry, budget)?;
        }
        Ok(())
    }

    /// Puts every kept pattern on the frontier.
    pub(in crate::recovery) fn release_patterns(
        &mut self,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), PassStop> {
        let entries: Vec<_> = self.pattern_candidates.keys().copied().collect();
        for entry in entries {
            self.enqueue(entry, budget)?;
        }
        Ok(())
    }

    /// Takes back the entries that only the `refuted` slots of data stated.
    pub(in crate::recovery) fn withdraw_slots(&mut self, refuted: &BTreeSet<VirtualAddress>) {
        let (seeds, declared_entries) = (&mut self.seeds, &mut self.declared_entries);
        seeds.retain(|entry, evidence| {
            evidence.retain(|evidence| {
                evidence.origin != SeedOrigin::StoredAddress
                    || evidence.source.is_none_or(|slot| !refuted.contains(&slot))
            });
            if evidence.is_empty() {
                declared_entries.remove(entry);
            }
            !evidence.is_empty()
        });
    }

    /// Takes back the given entries, whose code belongs to other functions.
    pub(in crate::recovery) fn withdraw(&mut self, entries: &BTreeSet<VirtualAddress>) {
        for entry in entries {
            self.seeds.remove(entry);
            self.declared_entries.remove(entry);
        }
    }
}
