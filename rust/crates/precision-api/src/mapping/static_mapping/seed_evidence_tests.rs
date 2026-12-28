use super::StaticMapping;
use precision_binary_model::VirtualAddress;
use precision_contract::precision::analysis::v1 as wire;
use precision_fixtures::survives;
use precision_static_analysis::{FunctionCandidate, SeedEvidence, SeedOrigin};

#[test]
fn prologue_hypothesis_origin_and_source_presence_survive_both_codecs() {
    assert_seed_evidence(
        SeedOrigin::ProloguePattern,
        wire::StaticSeedOrigin::STATIC_SEED_ORIGIN_PROLOGUE_PATTERN,
    );
}

#[test]
fn import_thunk_hypothesis_origin_and_slot_presence_survive_both_codecs() {
    assert_seed_evidence(
        SeedOrigin::ImportThunk,
        wire::StaticSeedOrigin::STATIC_SEED_ORIGIN_IMPORT_THUNK,
    );
}

#[test]
fn initializer_hypothesis_origin_and_table_slot_presence_survive_both_codecs() {
    assert_seed_evidence(
        SeedOrigin::InitializerTable,
        wire::StaticSeedOrigin::STATIC_SEED_ORIGIN_INITIALIZER_TABLE,
    );
}

#[test]
fn seh_registration_and_scope_provenance_survive_both_codecs() {
    assert_seed_evidence(
        SeedOrigin::SehRegistration,
        wire::StaticSeedOrigin::STATIC_SEED_ORIGIN_SEH_REGISTRATION,
    );
    assert_seed_evidence(
        SeedOrigin::SehScope,
        wire::StaticSeedOrigin::STATIC_SEED_ORIGIN_SEH_SCOPE,
    );
    assert_seed_evidence(
        SeedOrigin::SehHelper,
        wire::StaticSeedOrigin::STATIC_SEED_ORIGIN_SEH_HELPER,
    );
}

fn assert_seed_evidence(origin: SeedOrigin, expected: wire::StaticSeedOrigin) {
    for source in [
        None,
        Some(VirtualAddress::new(0)),
        Some(VirtualAddress::new(u64::MAX)),
    ] {
        let function = FunctionCandidate::builder()
            .entry(VirtualAddress::new(u64::MAX))
            .evidence(vec![
                SeedEvidence::builder()
                    .origin(origin)
                    .maybe_source(source)
                    .build(),
            ])
            .blocks(Vec::new())
            .build();
        let projected = StaticMapping::function(&function);
        assert_eq!(projected.evidence[0].origin.as_known(), Some(expected));
        assert_eq!(
            projected.evidence[0].source,
            source.map(VirtualAddress::get)
        );
        survives(&projected);
    }
}
