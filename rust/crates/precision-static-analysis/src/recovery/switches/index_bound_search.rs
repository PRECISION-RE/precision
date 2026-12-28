use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_decoder::{
    CpuFlags, GuardEdge, SwitchIndexRange, SwitchInstruction, TypedInstruction, UnsignedCondition,
    ValuePlace, ValueWidth, X86Register32,
};
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use super::super::graph::instruction_graph::end;
use super::earlier_place::{earlier_place, whole};
use super::proven_index::ProvenIndex;
use super::register_origins::RegisterOrigins;
use super::search_trace::SearchTrace;
use crate::IndexBound;

/// Finds the instructions that bound the index of an indexed jump.
///
/// The bound holds only when each path that reaches the dispatch carries one.
/// The index is followed through one negation and one table of bytes.
#[derive(Debug, Clone, Copy)]
pub(super) struct IndexBoundSearch<'a> {
    pub(super) origins: RegisterOrigins<'a>,
    pub(super) image: &'a LoadedImage,
    pub(super) bytes: &'a [u8],
}

/// What settles the value of an index on one path.
#[derive(Debug, Clone, Copy)]
enum Settled {
    /// The value lies under an unsigned bound.
    Bounded(BoundedValue),
    /// The value is this constant.
    Constant(u32),
    /// The value comes from another value, which is the index to bound.
    Derived(Derivation),
    /// A comparison that this search cannot turn into a bound decides the value.
    Undecided,
}

/// A value that lies under an unsigned bound.
#[derive(Debug, Clone, Copy)]
struct BoundedValue {
    count: u64,
    bound: IndexBound,
    /// Register that holds the value at the bound, absent for a value in memory.
    register: Option<X86Register32>,
}

/// An instruction that computes an index from the value `source` holds before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Derivation {
    instruction: VirtualAddress,
    source: X86Register32,
    kind: DerivationKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DerivationKind {
    /// Two's-complement negation: the slots run downwards.
    Negation,
    /// Zero-extending load of one byte of this table.
    TableByte(VirtualAddress),
}

impl IndexBoundSearch<'_> {
    /// Bound of the value `register` holds when `dispatch` runs, when every path proves one.
    pub(super) fn prove(
        &self,
        dispatch: VirtualAddress,
        register: X86Register32,
        budget: &PassBudget<'_>,
    ) -> Result<Option<ProvenIndex>, PassStop> {
        let mut trace = SearchTrace::default();
        let mut index_table = None;
        let mut descending = false;
        let (mut start, mut place) = (dispatch, whole(register));
        loop {
            let Some(settled) = self.origins.before(
                start,
                place,
                &mut trace,
                budget,
                |source, edge, held, trace| self.settle(source, edge, held, trace, budget),
            )?
            else {
                return Ok(None);
            };
            match combine(&settled) {
                Some(Settled::Bounded(value)) => {
                    return Ok(Some(ProvenIndex {
                        count: value.count,
                        bound: value.bound,
                        register: value.register.unwrap_or(register),
                        index_table,
                        descending,
                        path: trace.path,
                    }));
                }
                Some(Settled::Derived(derivation)) => {
                    match derivation.kind {
                        DerivationKind::Negation if !descending && index_table.is_none() => {
                            descending = true;
                        }
                        DerivationKind::TableByte(table)
                            if !descending && index_table.is_none() =>
                        {
                            index_table = Some(table);
                        }
                        DerivationKind::Negation | DerivationKind::TableByte(_) => {
                            return Ok(None);
                        }
                    }
                    (start, place) = (derivation.instruction, whole(derivation.source));
                }
                Some(Settled::Constant(_) | Settled::Undecided) | None => return Ok(None),
            }
        }
    }

    fn settle(
        &self,
        source: VirtualAddress,
        edge: GuardEdge,
        place: ValuePlace,
        trace: &mut SearchTrace,
        budget: &PassBudget<'_>,
    ) -> Result<Option<Settled>, PassStop> {
        let Some(instruction) = self.origins.instructions.get(&source) else {
            return Ok(None);
        };
        Ok(match instruction.switch_instruction() {
            Some(SwitchInstruction::Guard { condition, target }) => {
                let default_target = match edge {
                    GuardEdge::Fallthrough => target,
                    GuardEdge::Taken => end(source, instruction),
                };
                let order = Order::Unsigned { condition, edge };
                match self.guarded(source, place, order, trace, budget)? {
                    Tested::Bounded(compared) => Some(Settled::Bounded(BoundedValue {
                        count: compared.count,
                        bound: IndexBound::Guard {
                            comparison: compared.comparison,
                            guard: source,
                            default_target,
                        },
                        register: compared.register,
                    })),
                    Tested::Undecided => Some(Settled::Undecided),
                    Tested::Unrelated => None,
                }
            }
            Some(SwitchInstruction::SignedGuard) => {
                match self.guarded(source, place, Order::Signed, trace, budget)? {
                    Tested::Undecided => Some(Settled::Undecided),
                    Tested::Bounded(_) | Tested::Unrelated => None,
                }
            }
            Some(SwitchInstruction::Mask {
                register: masked,
                mask,
            }) if whole(masked) == place => Some(Settled::Bounded(BoundedValue {
                count: u64::from(mask) + 1,
                bound: IndexBound::Mask {
                    instruction: source,
                },
                register: Some(masked),
            })),
            Some(SwitchInstruction::Negate { register: negated }) if whole(negated) == place => {
                Some(Settled::Derived(Derivation {
                    instruction: source,
                    source: negated,
                    kind: DerivationKind::Negation,
                }))
            }
            Some(SwitchInstruction::ByteIndexLoad {
                destination,
                index,
                table,
            }) if whole(destination) == place && self.is_mapped(table) => {
                Some(Settled::Derived(Derivation {
                    instruction: source,
                    source: index,
                    kind: DerivationKind::TableByte(table),
                }))
            }
            _ => self
                .constant(source, place, trace, budget)?
                .map(Settled::Constant),
        })
    }

    /// Whether the image file holds the byte at `address`; a field of an object lies far below.
    fn is_mapped(&self, address: VirtualAddress) -> bool {
        self.image.mapped_bytes_at(self.bytes, address).is_some()
    }

    /// What the comparison a guard tests tells of the value that `place` holds at the guard.
    ///
    /// The instructions between the two form one path, and leave the tested flags as the comparison set them.
    /// The nearest comparison decides: a compiler bounds the index right before the jump.
    /// So a signed one, or one of a part of the value, leaves it undecided.
    fn guarded(
        &self,
        guard: VirtualAddress,
        place: ValuePlace,
        order: Order,
        trace: &mut SearchTrace,
        budget: &PassBudget<'_>,
    ) -> Result<Tested, PassStop> {
        let mut crossed = BTreeSet::from([guard]);
        let mut address = guard;
        let mut place = place;
        while trace.step(budget)? {
            let Some((source, typed)) = self
                .origins
                .only_predecessor(address)
                .and_then(|source| Some((source, self.origins.instructions.get(&source)?.typed())))
            else {
                return Ok(Tested::Unrelated);
            };
            let compared = match typed.switch_instruction() {
                Some(SwitchInstruction::CompareRegisters { left, right }) => self
                    .constant_before(source, right, trace, budget)?
                    .map(|bound| (whole(left), bound)),
                _ => compared_with_a_constant(typed),
            };
            let admitted = match (compared, order) {
                (Some((compared, _)), Order::Signed) if compare(compared, place).is_some() => {
                    return Ok(Tested::Undecided);
                }
                (Some((compared, bound)), Order::Unsigned { condition, edge }) => {
                    let count = SwitchIndexRange::from_guard(bound, condition, edge)
                        .map(SwitchIndexRange::count)
                        .filter(|count| *count > 0);
                    match (count, compare(compared, place)) {
                        (Some(count), Some(Compared::Whole)) => Some(count),
                        // A value that fits in the read bytes is the value of these bytes.
                        (Some(count), Some(Compared::Wider(read)))
                            if count <= read.value_count() =>
                        {
                            Some(count)
                        }
                        (Some(_), Some(Compared::Wider(_) | Compared::Narrower)) => {
                            return Ok(Tested::Undecided);
                        }
                        (None, _) | (_, None) => None,
                    }
                }
                _ => None,
            };
            if let Some(count) = admitted {
                trace.path.append(&mut crossed);
                return Ok(Tested::Bounded(ComparedValue {
                    count,
                    comparison: source,
                    register: match place {
                        ValuePlace::Register(part) => Some(part.register),
                        ValuePlace::Memory(_) => None,
                    },
                }));
            }
            let keeps_flags = typed
                .flags_written()
                .is_some_and(|written| !written.intersects(order.flags_read()));
            let Some(earlier) = earlier_place(typed, place).filter(|_| keeps_flags) else {
                return Ok(Tested::Unrelated);
            };
            place = earlier;
            address = source;
            crossed.insert(address);
        }
        Ok(Tested::Undecided)
    }

    /// The constant that every path to `address` leaves in `register`.
    fn constant_before(
        &self,
        address: VirtualAddress,
        register: X86Register32,
        trace: &mut SearchTrace,
        budget: &PassBudget<'_>,
    ) -> Result<Option<u32>, PassStop> {
        let constants = trace.aside(|trace| {
            self.origins.before(
                address,
                whole(register),
                trace,
                budget,
                |source, _, held, trace| self.constant(source, held, trace, budget),
            )
        })?;
        Ok(constants.and_then(|constants| {
            let (first, others) = constants.split_first()?;
            others.iter().all(|other| other == first).then_some(*first)
        }))
    }

    /// The constant the instruction at `source` puts in `place`, moved to a register or carried by the stack.
    fn constant(
        &self,
        source: VirtualAddress,
        place: ValuePlace,
        trace: &mut SearchTrace,
        budget: &PassBudget<'_>,
    ) -> Result<Option<u32>, PassStop> {
        let typed_at = |address| Some(self.origins.instructions.get(&address)?.typed());
        let Some(typed) = typed_at(source) else {
            return Ok(None);
        };
        if let Some(assigned) = typed.register_immediate()
            && whole(assigned.register) == place
        {
            return Ok(Some(assigned.value));
        }
        if typed.popped_register().map(whole) != Some(place) {
            return Ok(None);
        }
        let mut address = source;
        while trace.step(budget)? {
            let Some(earlier) = self.origins.only_predecessor(address) else {
                return Ok(None);
            };
            address = earlier;
            let Some(typed) = typed_at(address) else {
                return Ok(None);
            };
            if let Some(pushed) = typed.pushed_immediate() {
                return Ok(Some(pushed));
            }
            let uses_stack = [typed.registers_read(), typed.registers_written()]
                .into_iter()
                .any(|used| used.is_none_or(|used| used.contains(X86Register32::Esp)));
            if uses_stack {
                return Ok(None);
            }
        }
        Ok(None)
    }
}

/// The one evidence several paths agree on: the widest bound, or the same derivation on each.
///
/// A constant is only a value a bound admits, never a bound.
fn combine(settled: &[Settled]) -> Option<Settled> {
    let mut widest: Option<BoundedValue> = None;
    let mut derived: Option<Derivation> = None;
    let mut largest_constant = None;
    for settled in settled {
        match settled {
            Settled::Bounded(value) => {
                if widest.is_none_or(|widest| widest.count < value.count) {
                    widest = Some(*value);
                }
            }
            Settled::Constant(value) => largest_constant = largest_constant.max(Some(*value)),
            Settled::Derived(derivation) => {
                if derived.is_some_and(|known| known != *derivation) {
                    return None;
                }
                derived = Some(*derivation);
            }
            Settled::Undecided => return None,
        }
    }
    match (widest, derived, largest_constant) {
        (Some(value), None, constant)
            if constant.is_none_or(|constant| u64::from(constant) < value.count) =>
        {
            Some(Settled::Bounded(value))
        }
        (None, Some(derivation), None) => Some(Settled::Derived(derivation)),
        _ => None,
    }
}

/// A comparison with a constant, and the count of values the guard after it admits.
#[derive(Debug, Clone, Copy)]
struct ComparedValue {
    count: u64,
    comparison: VirtualAddress,
    register: Option<X86Register32>,
}

/// How the bytes that a comparison reads lie to the bytes of the index.
#[derive(Debug, Clone, Copy)]
enum Compared {
    /// They are the same bytes.
    Whole,
    /// They hold the bytes of the index, which have this width, and more.
    Wider(ValueWidth),
    /// They are a part of the bytes of the index.
    Narrower,
}

/// How the bytes at `compared` lie to those at `index`, or nothing when they start elsewhere.
fn compare(compared: ValuePlace, index: ValuePlace) -> Option<Compared> {
    let (compared, index) = match (compared, index) {
        (ValuePlace::Register(compared), ValuePlace::Register(index)) => (
            (compared.register == index.register).then_some(compared.width)?,
            index.width,
        ),
        (ValuePlace::Memory(compared), ValuePlace::Memory(index)) => {
            let is_same =
                (compared.base, compared.displacement) == (index.base, index.displacement);
            (is_same.then_some(compared.width)?, index.width)
        }
        (ValuePlace::Register(_), ValuePlace::Memory(_))
        | (ValuePlace::Memory(_), ValuePlace::Register(_)) => return None,
    };
    Some(match compared.cmp(&index) {
        std::cmp::Ordering::Equal => Compared::Whole,
        std::cmp::Ordering::Greater => Compared::Wider(index),
        std::cmp::Ordering::Less => Compared::Narrower,
    })
}

/// The place that the instruction compares with an immediate operand, and that operand.
fn compared_with_a_constant(typed: &TypedInstruction) -> Option<(ValuePlace, u32)> {
    match typed.switch_instruction()? {
        SwitchInstruction::Compare { register, bound } => Some((whole(register), bound)),
        SwitchInstruction::ComparePart { part, bound } => Some((ValuePlace::Register(part), bound)),
        SwitchInstruction::CompareMemory { place, bound } => {
            Some((ValuePlace::Memory(place), bound))
        }
        _ => None,
    }
}

/// How a conditional branch orders the two values its comparison read.
#[derive(Debug, Clone, Copy)]
enum Order {
    Unsigned {
        condition: UnsignedCondition,
        edge: GuardEdge,
    },
    Signed,
}

impl Order {
    /// Flags the branch reads; every signed order reads some of the three.
    const fn flags_read(self) -> CpuFlags {
        match self {
            Self::Unsigned { condition, .. } => condition.flags_read(),
            Self::Signed => CpuFlags::ZERO
                .union(CpuFlags::SIGN)
                .union(CpuFlags::OVERFLOW),
        }
    }
}

/// What a guard tells of the index.
#[derive(Debug, Clone, Copy)]
enum Tested {
    /// The guard keeps the index under a bound.
    Bounded(ComparedValue),
    /// The guard tests the index in a way that gives no bound.
    Undecided,
    /// The guard tests something else.
    Unrelated,
}
