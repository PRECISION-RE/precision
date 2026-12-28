use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use precision_binary_model::{StageAddress, VirtualAddress};
use precision_claims::CrossReferenceKind;
use precision_disassembly::InstructionLine;
use precision_pass_host::{PassBudget, PassStop};
use precision_static_analysis::TransferDestination;

use super::code_walk::{CodeWalk, Step};
use super::{CodeBlock, CodeLine, CodeName, CodeReference, CodeSource, CodeString};
use crate::query::address_facts::AddressFacts;
use crate::query::import_names::import_names;
use crate::query::interval_index::{Interval, IntervalIndex};
use crate::query::overlay::ClaimOverlay;
use crate::query::reference_search::described;
use crate::query::report_index::ReportReference;
use crate::query::{
    AddressComment, CodeError, HoldingFunction, QueryView, ReferenceKind, RowSupport,
};

/// Which instructions of a walk make a page.
#[derive(Debug, Clone, Copy)]
pub(super) struct CodePage {
    /// Address of the last instruction of the previous page.
    pub(super) after: Option<VirtualAddress>,
    /// Most instructions of the page.
    pub(super) limit: usize,
}

/// The line before the one being described, which decides whether that one starts a block.
struct Previous {
    end: u64,
    functions: Vec<HoldingFunction>,
    /// Whether it is a call, so that the next instruction is where it returns to.
    calls: bool,
}

/// What the report and the effective facts say beside the instructions of one view.
pub(super) struct CodeDescriber<'a> {
    view: &'a QueryView,
    overlay: &'a ClaimOverlay,
    facts: AddressFacts,
    imports: BTreeMap<VirtualAddress, String>,
    /// The instruction starts of each block read for this page, by the start and the end of the block.
    read: RefCell<BTreeMap<(VirtualAddress, VirtualAddress), Vec<VirtualAddress>>>,
}

impl<'a> CodeDescriber<'a> {
    pub(super) fn new(
        view: &'a QueryView,
        overlay: &'a ClaimOverlay,
        budget: &PassBudget<'_>,
    ) -> Result<Self, PassStop> {
        Ok(Self {
            view,
            overlay,
            facts: view.address_facts(budget)?,
            imports: import_names(view.image()),
            read: RefCell::default(),
        })
    }

    pub(super) const fn facts(&self) -> &AddressFacts {
        &self.facts
    }

    pub(super) const fn imports(&self) -> &BTreeMap<VirtualAddress, String> {
        &self.imports
    }

    /// The described instructions of `page`, in address order.
    pub(super) fn lines(
        &self,
        walk: &CodeWalk<'_>,
        page: CodePage,
        budget: &mut PassBudget<'_>,
    ) -> Result<Vec<CodeLine>, CodeError> {
        let mut previous = match page.after.and_then(|after| walk.decode(after)) {
            Some(step) => Some(Previous {
                end: end_of(&step),
                functions: self.holders(walk, step.address, budget)?,
                calls: self.calls(step.address),
            }),
            None => None,
        };
        let context = budget.context();
        let checkpoint = || context.checkpoint();
        let mut steps = walk.steps(page.after, &checkpoint)?;
        // The instructions read ahead of the one described: those that start inside it, and the next one.
        let mut ahead: VecDeque<Step<'_>> = VecDeque::new();
        let mut lines = Vec::new();
        while lines.len() < page.limit {
            let step = match ahead.pop_front() {
                Some(step) => step,
                None => match steps.advance()? {
                    Some((_, step)) => step,
                    None => break,
                },
            };
            budget.checkpoint()?;
            let address = step.address;
            let end = end_of(&step);
            while ahead.back().is_none_or(|later| later.address.get() < end) {
                let Some((_, later)) = steps.advance()? else {
                    break;
                };
                ahead.push_back(later);
            }
            let functions = self.holders(walk, address, budget)?;
            let block = self
                .block(walk, previous.as_ref(), address, &functions, budget)?
                .map(|sources| CodeBlock {
                    sources,
                    functions: functions.clone(),
                });
            previous = Some(Previous {
                end,
                functions,
                calls: self.calls(address),
            });
            let line = CodeLine {
                instruction: InstructionLine::new(&step.entry, step.bytes, budget)?,
                block,
                names: self
                    .covered(&self.facts.names, address, end, &ahead)
                    .into_iter()
                    .map(|(address, name)| CodeName {
                        address,
                        name: name.clone(),
                    })
                    .collect(),
                comments: self
                    .covered(&self.facts.comments, address, end, &ahead)
                    .into_iter()
                    .map(|(_, comment): (_, &AddressComment)| comment.clone())
                    .collect(),
                references: self.references(address),
            };
            budget.charge_storage::<CodeLine>(retained(&line))?;
            lines.push(line);
        }
        Ok(lines)
    }

    /// What `facts` holds at the addresses the line at `address` covers, in address order.
    ///
    /// An address inside instructions that overlap goes to the last of them that holds it.
    /// The line covers too the bytes after it that no block holds, up to the next line.
    /// `later` are the instructions after it, those that start inside it and the next one.
    fn covered<'facts, T>(
        &self,
        facts: &'facts BTreeMap<VirtualAddress, Vec<T>>,
        address: VirtualAddress,
        end: u64,
        later: &VecDeque<Step<'_>>,
    ) -> Vec<(VirtualAddress, &'facts T)> {
        let next = later.front().map_or(end, |step| step.address.get());
        facts
            .range(address..VirtualAddress::new(next.max(end)))
            .filter(move |&(&found, _)| {
                if found.get() < end {
                    !later
                        .iter()
                        .any(|step| step.address <= found && found.get() < end_of(step))
                } else {
                    !self.in_a_block(VirtualAddress::new(end), found)
                }
            })
            .flat_map(|(&found, values)| values.iter().map(move |value| (found, value)))
            .collect()
    }

    /// Whether a block of the report or of a claim holds `address`, or starts between `from` and it.
    fn in_a_block(&self, from: VirtualAddress, address: VirtualAddress) -> bool {
        let holds = |blocks: &IntervalIndex| {
            blocks.holding(address).next().is_some()
                || from.get().checked_sub(1).is_some_and(|before| {
                    blocks
                        .next_start_after(VirtualAddress::new(before))
                        .is_some_and(|start| start <= address)
                })
        };
        holds(self.view.report().index().blocks()) || holds(self.overlay.claimed())
    }

    /// The transfers into the block that starts at `address`, `None` when no header starts there.
    ///
    /// The report ends a block at each call; its return point starts no header unless a transfer reaches it.
    fn block(
        &self,
        walk: &CodeWalk<'_>,
        previous: Option<&Previous>,
        address: VirtualAddress,
        functions: &[HoldingFunction],
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<Vec<CodeSource>>, PassStop> {
        let changed = previous.is_none_or(|previous| {
            previous.end != address.get() || previous.functions != functions
        });
        if !changed && !walk.starts_block(address) {
            return Ok(None);
        }
        let sources = self.sources(walk, address, functions, budget)?;
        let returns_there = previous.is_some_and(|previous| previous.calls);
        Ok((changed || !sources.is_empty() || !returns_there).then_some(sources))
    }

    /// Whether the report records a call at `address`.
    fn calls(&self, address: VirtualAddress) -> bool {
        self.view
            .report()
            .index()
            .of_source(address)
            .iter()
            .any(|row| {
                matches!(
                    row.transfer,
                    Some(
                        ReferenceKind::Call
                            | ReferenceKind::CallThroughSlot
                            | ReferenceKind::UnresolvedCall
                    )
                )
            })
    }

    /// The functions holding the instruction at `address`, each with its support there.
    ///
    /// A candidate of the report holds it when the decode of one of its blocks reads it, and a claim when its
    /// coverage holds its address.
    fn holders(
        &self,
        walk: &CodeWalk<'_>,
        address: VirtualAddress,
        budget: &mut PassBudget<'_>,
    ) -> Result<Vec<HoldingFunction>, PassStop> {
        let mut report = Vec::new();
        for block in self.view.report().index().blocks().holding(address) {
            if self.reads(walk, *block, address, budget)? {
                report.push(block.entry);
            }
        }
        report.sort_unstable();
        report.dedup();
        Ok(self
            .overlay
            .holding(&report, address)
            .into_iter()
            .map(|(entry, support, claims)| HoldingFunction {
                entry,
                support: self.support_at(entry, support, &report, address),
                claims,
            })
            .collect())
    }

    /// Whether the decode of `block` from its start reads an instruction at `address`.
    ///
    /// A block is read once for a page, under the deadline, each start charged before it is kept.
    fn reads(
        &self,
        walk: &CodeWalk<'_>,
        block: Interval,
        address: VirtualAddress,
        budget: &mut PassBudget<'_>,
    ) -> Result<bool, PassStop> {
        let key = (block.start, block.end_exclusive);
        if let Some(starts) = self.read.borrow().get(&key) {
            return Ok(starts.binary_search(&address).is_ok());
        }
        let mut starts = Vec::new();
        let mut at = block.start;
        while at < block.end_exclusive {
            budget.checkpoint()?;
            budget.charge_payload(size_of::<VirtualAddress>())?;
            starts.push(at);
            let Some(step) = walk.decode(at) else {
                break;
            };
            at = VirtualAddress::new(end_of(&step));
        }
        let found = starts.binary_search(&address).is_ok();
        self.read.borrow_mut().insert(key, starts);
        Ok(found)
    }

    /// A contested coverage is claimed where every body, and the report's candidate, hold the address.
    fn support_at(
        &self,
        entry: VirtualAddress,
        support: RowSupport,
        report: &[VirtualAddress],
        address: VirtualAddress,
    ) -> RowSupport {
        if support != RowSupport::Contested {
            return support;
        }
        let Some(coverage) = self.overlay.coverage.get(&entry) else {
            return support;
        };
        let by_every_body = coverage.bodies.iter().all(|body| {
            body.iter()
                .any(|&(start, length)| address >= start && address.get() - start.get() < length)
        });
        let by_report = self.view.report().index().candidate(entry).is_none()
            || report.binary_search(&entry).is_ok();
        if by_every_body && by_report {
            RowSupport::Claimed
        } else {
            support
        }
    }

    /// The branches, jumps and switch cases from the holders of a block into its first instruction.
    fn sources(
        &self,
        walk: &CodeWalk<'_>,
        address: VirtualAddress,
        functions: &[HoldingFunction],
        budget: &mut PassBudget<'_>,
    ) -> Result<Vec<CodeSource>, PassStop> {
        let index = self.view.report().index();
        let mut recorded: BTreeMap<VirtualAddress, Option<ReportReference>> = index
            .to_destination(address)
            .filter(|row| {
                matches!(
                    row.transfer,
                    Some(
                        ReferenceKind::Branch | ReferenceKind::TailCall | ReferenceKind::SwitchCase
                    )
                )
            })
            .map(|row| (row.source, Some(row)))
            .collect();
        let destination = StageAddress::RuntimeImage(address);
        for source in self.overlay.stated_to(destination) {
            let StageAddress::RuntimeImage(source) = source else {
                continue;
            };
            let jumps = self
                .overlay
                .references
                .get(&(StageAddress::RuntimeImage(source), destination))
                .is_some_and(|stated| stated.relations.contains_key(&CrossReferenceKind::Jump));
            if jumps {
                recorded.entry(source).or_insert(None);
            }
        }
        let mut sources = Vec::new();
        for (source, row) in recorded {
            let shared = self
                .holders(walk, source, budget)?
                .iter()
                .any(|held| functions.iter().any(|holder| holder.entry == held.entry));
            let key = (StageAddress::RuntimeImage(source), Some(destination));
            let Some((kind, relations)) =
                shared.then(|| described(self.overlay, key, row)).flatten()
            else {
                continue;
            };
            let support = relations
                .iter()
                .find(|relation| relation.relation == CrossReferenceKind::Jump)
                .map_or(RowSupport::ReportCandidate, |relation| relation.support);
            sources.push(CodeSource {
                source,
                kind,
                support,
                cases: self.cases(source, address),
            });
        }
        Ok(sources)
    }

    /// Indexes of the table of `dispatch` whose slot leads to `destination`.
    fn cases(&self, dispatch: VirtualAddress, destination: VirtualAddress) -> Vec<u32> {
        let report = &self.view.report().stored().report;
        let cases: BTreeSet<u32> = self
            .view
            .report()
            .index()
            .table(dispatch)
            .and_then(|position| report.jump_tables.get(position))
            .into_iter()
            .flat_map(|table| &table.entries)
            .filter(|entry| entry.target == destination)
            .map(|entry| entry.index)
            .collect();
        cases.into_iter().collect()
    }

    /// What the instruction at `address` refers to.
    fn references(&self, address: VirtualAddress) -> Vec<CodeReference> {
        self.view
            .keys_of_source(self.overlay, address)
            .into_iter()
            .filter_map(|(key, row)| {
                let (kind, relations) = described(self.overlay, key, row)?;
                let destination = key.1;
                let runtime = match destination {
                    Some(StageAddress::RuntimeImage(runtime)) => Some(runtime),
                    Some(StageAddress::FileImage(_)) | None => None,
                };
                Some(CodeReference {
                    destination,
                    kind,
                    relations,
                    destination_names: runtime
                        .and_then(|runtime| self.facts.names.get(&runtime).cloned())
                        .unwrap_or_default(),
                    import: runtime.and_then(|runtime| self.import(runtime)),
                    strings: runtime.map_or_else(Vec::new, |runtime| self.strings(runtime)),
                    cases: runtime.map_or_else(Vec::new, |runtime| self.cases(address, runtime)),
                })
            })
            .collect()
    }

    /// The import whose slot `destination` is, or that the thunk at `destination` reaches.
    fn import(&self, destination: VirtualAddress) -> Option<String> {
        if let Some(name) = self.imports.get(&destination) {
            return Some(name.clone());
        }
        let report = &self.view.report().stored().report;
        let position = self.view.report().index().candidate(destination)?;
        match report.functions.get(position)?.thunk.as_ref()?.destination {
            TransferDestination::ImportSlot(slot) => self.imports.get(&slot).cloned(),
            _ => None,
        }
    }

    fn strings(&self, address: VirtualAddress) -> Vec<CodeString> {
        let report = &self.view.report().stored().report;
        self.view
            .report()
            .index()
            .strings_at(address)
            .iter()
            .filter_map(|&position| report.strings.get(position))
            .map(|string| CodeString {
                encoding: string.encoding,
                text: string.text.clone(),
            })
            .collect()
    }
}

/// The address after the instruction of `step`.
fn end_of(step: &Step<'_>) -> u64 {
    step.address
        .get()
        .saturating_add(u64::from(step.entry.length()))
}

/// Bytes a described line holds beside its instruction, which is charged as it is built.
fn retained(line: &CodeLine) -> usize {
    let names = |names: &[crate::query::FunctionName]| {
        names.iter().map(|name| name.text.len()).sum::<usize>()
    };
    let comments: usize = line.comments.iter().map(|comment| comment.text.len()).sum();
    let references: usize = line
        .references
        .iter()
        .map(|reference| {
            size_of_val(reference)
                + names(&reference.destination_names)
                + reference.import.as_ref().map_or(0, String::len)
                + reference
                    .strings
                    .iter()
                    .map(|string| string.text.len())
                    .sum::<usize>()
                + size_of_val(reference.cases.as_slice())
        })
        .sum();
    let block = line.block.as_ref().map_or(0, |block| {
        size_of_val(block.functions.as_slice()) + size_of_val(block.sources.as_slice())
    });
    let own_names: usize = line
        .names
        .iter()
        .map(|named| size_of_val(named) + named.name.text.len())
        .sum();
    own_names + comments + references + block
}
