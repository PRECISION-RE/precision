use std::collections::BTreeSet;
use std::sync::Arc;

use precision_attribution::TrackingLevel;
use precision_binary_model::{AddressRange, MappedSegment};
use precision_claims::{
    Claim, ClaimContent, EvidenceClass, FactValue, Policy, Producer, ProducerName, ProducerVersion,
    ReturnBehavior, SourceClass,
};
use precision_clock::{Clock, ManualClock};
use precision_pass_host::Deadline;
use precision_resource_bounds::ResourceBounds;

use super::*;

const LOWER_RUNTIME: u64 = 0x1000;
const UPPER_RUNTIME: u64 = 0x2000;
const LOWER_FILE: u64 = 0x100;
const UPPER_FILE: u64 = 0x200;
const SEGMENT_BYTES: u64 = 0x20;

fn segment(file: u64, runtime: u64) -> MappedSegment {
    MappedSegment::builder()
        .file(
            AddressRange::builder()
                .start(FileOffset::new(file))
                .length(SEGMENT_BYTES)
                .build()
                .unwrap(),
        )
        .runtime(
            AddressRange::builder()
                .start(VirtualAddress::new(runtime))
                .length(SEGMENT_BYTES)
                .build()
                .unwrap(),
        )
        .build()
        .unwrap()
}

fn claim(input: InputIdentity, address: StageAddress, behavior: ReturnBehavior) -> Claim {
    Claim::new(
        ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(input, address))
            .value(FactValue::NoReturn { behavior })
            .source(SourceClass::HumanDecision)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("return-facts-fixture").unwrap())
                    .version(ProducerVersion::new("1").unwrap())
                    .build(),
            )
            .attribution(
                TrackingLevel::Complete.project(&precision_fixtures::human("test", "alice")),
            )
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap(),
    )
}

fn file(offset: u64) -> StageAddress {
    StageAddress::FileImage(FileOffset::new(offset))
}

#[test]
fn mapped_addresses_keep_the_legacy_witness_when_file_order_differs() {
    use ReturnBehavior::{DoesNotReturn, Returns};
    let input = InputIdentity::of_content(b"mapped return facts");
    let other = InputIdentity::of_content(b"foreign input");
    let mapping = StageMapping::new(vec![
        segment(LOWER_FILE, UPPER_RUNTIME),
        segment(UPPER_FILE, LOWER_RUNTIME),
    ])
    .unwrap();
    let claims = [
        claim(input, file(LOWER_FILE + 2), DoesNotReturn),
        claim(input, file(UPPER_FILE + 4), DoesNotReturn),
        claim(input, file(LOWER_FILE + 8), Returns),
        claim(input, file(UPPER_FILE + SEGMENT_BYTES), DoesNotReturn),
        claim(
            input,
            StageAddress::RuntimeImage(VirtualAddress::new(LOWER_RUNTIME)),
            DoesNotReturn,
        ),
        claim(other, file(UPPER_FILE + 1), DoesNotReturn),
    ];
    let bounds = ResourceBounds::default();
    let context =
        precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
    let memory = ScopedMemory::new(&context);
    let policy = Policy::default();
    let analysed = [input, other];
    let facts = ScopedResolvedFacts::collect(&claims, &policy, &analysed, &memory, &mut || {
        context.checkpoint()
    })
    .unwrap();
    let captured =
        NativeReturnFacts::collect(input, &mapping, &facts, &mut PassBudget::new(&context))
            .unwrap();
    assert_eq!(
        captured.addresses(),
        [
            VirtualAddress::new(LOWER_RUNTIME + 4),
            VirtualAddress::new(UPPER_RUNTIME + 2)
        ]
    );

    let legacy = precision_claims::resolve(&claims, &policy, &analysed);
    let legacy_addresses: BTreeSet<_> = legacy
        .facts()
        .iter()
        .filter_map(|fact| {
            let element = fact.fact().element();
            if element.input() != Some(input) || !fact.value().proves_no_return() {
                return None;
            }
            let StageAddress::FileImage(offset) = element.address()? else {
                return None;
            };
            mapping.file_offset_to_runtime_address(offset).ok()
        })
        .collect();
    assert!(
        legacy_addresses
            .iter()
            .copied()
            .eq(captured.addresses().iter().copied())
    );
    let mut historical = InputIdentityHasher::new();
    historical.update(b"precision.no-return-facts.v1");
    historical.update(&(legacy_addresses.len() as u64).to_be_bytes());
    for address in legacy_addresses {
        historical.update(&address.get().to_be_bytes());
    }
    assert_eq!(captured.witness(), historical.finish());
}

#[test]
fn retained_source_and_return_addresses_share_the_original_account() {
    let input = InputIdentity::of_content(b"shared return-fact admission");
    let mapping = StageMapping::new(vec![segment(LOWER_FILE, LOWER_RUNTIME)]).unwrap();
    let claims = [claim(
        input,
        file(LOWER_FILE),
        ReturnBehavior::DoesNotReturn,
    )];
    for bound in [ResourceBound::EntryCount, ResourceBound::PassMemory] {
        let bounds = ResourceBounds::default();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let memory = ScopedMemory::new(&context);
        let facts = ScopedResolvedFacts::collect(
            &claims,
            &Policy::default(),
            &[input],
            &memory,
            &mut || context.checkpoint(),
        )
        .unwrap();
        let limit = bounds.limit(bound);
        let mut already_retained = PassBudget::new(&context);
        if bound == ResourceBound::EntryCount {
            already_retained.charge_entries(limit).unwrap();
        } else {
            let remaining = limit.checked_sub(memory.retained_bytes()).unwrap();
            already_retained
                .charge_payload(usize::try_from(remaining).unwrap())
                .unwrap();
        }
        let mut budget = PassBudget::new(&context);
        assert!(matches!(
            NativeReturnFacts::collect(input, &mapping, &facts, &mut budget),
            Err(PassStop::Bound(ResourceBoundError::LimitReached { bound: actual, limit: maximum, attempted }))
                if actual == bound && maximum == limit && attempted > limit
        ));
    }
}

#[test]
fn a_returns_claim_cannot_hide_the_original_deadline() {
    let input = InputIdentity::of_content(b"return-fact deadline");
    let mapping = StageMapping::new(vec![segment(LOWER_FILE, LOWER_RUNTIME)]).unwrap();
    let claims = [claim(input, file(LOWER_FILE), ReturnBehavior::Returns)];
    let bounds = ResourceBounds::default();
    let clock = Arc::new(ManualClock::new());
    let context = precision_fixtures::checked_pass_context_with_deadline(
        &bounds,
        PassBudget::resource_declarations(),
        Deadline::starting_with(
            Arc::clone(&clock) as Arc<dyn Clock>,
            bounds.pass_time_budget(),
        ),
    );
    let memory = ScopedMemory::new(&context);
    let facts =
        ScopedResolvedFacts::collect(&claims, &Policy::default(), &[input], &memory, &mut || {
            context.checkpoint()
        })
        .unwrap();
    clock.advance(bounds.pass_time_budget());
    assert!(matches!(
        NativeReturnFacts::collect(input, &mapping, &facts, &mut PassBudget::new(&context)),
        Err(PassStop::DeadlineReached)
    ));
}
