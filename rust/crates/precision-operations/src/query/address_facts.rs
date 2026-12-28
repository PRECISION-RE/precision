use std::collections::BTreeMap;

use precision_binary_model::{ImageStage, VirtualAddress};
use precision_claims::{EffectiveValue, NameSupport, PrimaryName, ScalarValue};
use precision_pass_host::{PassBudget, PassStop};

use super::{
    AddressComment, AddressPlacement, FunctionName, FunctionNameRole, FunctionReturn, QueryView,
    RowSupport,
};

/// What the effective facts of one input say about its addresses, by runtime address.
#[derive(Debug, Default)]
pub(super) struct AddressFacts {
    pub(super) names: BTreeMap<VirtualAddress, Vec<FunctionName>>,
    pub(super) returns: BTreeMap<VirtualAddress, Vec<FunctionReturn>>,
    pub(super) comments: BTreeMap<VirtualAddress, Vec<AddressComment>>,
}

impl QueryView {
    /// The names, return properties and comments of every address of the input.
    pub(super) fn address_facts(&self, budget: &PassBudget<'_>) -> Result<AddressFacts, PassStop> {
        let image = self.image();
        let input = image.identity();
        let mut facts = AddressFacts::default();
        for fact in self.resolution(budget)?.facts() {
            budget.checkpoint()?;
            let Some(element) = fact.fact().element().as_address() else {
                continue;
            };
            if element.input() != input {
                continue;
            }
            let stage = element.address().stage();
            let Some(address) = AddressPlacement::locate(image, element.address()).0 else {
                continue;
            };
            match fact.value() {
                EffectiveValue::Name { primary, aliases } => {
                    facts
                        .names
                        .entry(address)
                        .or_default()
                        .extend(names(primary, aliases, stage));
                }
                EffectiveValue::NoReturn { behavior } => {
                    let (candidates, support) = match behavior {
                        ScalarValue::Resolved { support } => (vec![support], RowSupport::Claimed),
                        ScalarValue::Unresolved { candidates } => {
                            (candidates.iter().collect(), RowSupport::Contested)
                        }
                        ScalarValue::Absent => continue,
                    };
                    facts
                        .returns
                        .entry(address)
                        .or_default()
                        .extend(candidates.into_iter().map(|candidate| FunctionReturn {
                            behavior: *candidate.value(),
                            stage,
                            support,
                            claims: candidate.claims().to_vec(),
                        }));
                }
                EffectiveValue::Comments { groups } => {
                    let comments = facts.comments.entry(address).or_default();
                    for group in groups {
                        comments.extend(group.entries().iter().map(|entry| AddressComment {
                            address,
                            text: entry.text().as_str().to_owned(),
                            stage,
                            source: group.source(),
                            claim: entry.claim(),
                        }));
                    }
                }
                _ => {}
            }
        }
        Ok(facts)
    }
}

fn names(primary: &PrimaryName, aliases: &[NameSupport], stage: ImageStage) -> Vec<FunctionName> {
    let named = |name: &NameSupport, role| FunctionName {
        text: name.name().as_str().to_owned(),
        role,
        stage,
        claims: name.claims().to_vec(),
    };
    let mut listed = match primary {
        PrimaryName::Resolved { name } => vec![named(name, FunctionNameRole::Primary)],
        PrimaryName::Unresolved { candidates } => candidates
            .iter()
            .map(|name| named(name, FunctionNameRole::Contested))
            .collect(),
        PrimaryName::Absent => Vec::new(),
    };
    listed.extend(
        aliases
            .iter()
            .map(|name| named(name, FunctionNameRole::Alias)),
    );
    listed
}
