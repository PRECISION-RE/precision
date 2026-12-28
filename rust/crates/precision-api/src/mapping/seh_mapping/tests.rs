use super::SehMapping;
use crate::mapping::StaticMapping;
use precision_binary_model::VirtualAddress;
use precision_contract::precision::analysis::v1 as wire;
use precision_fixtures::survives;
use precision_msvc::{
    MsvcMetadataError, Seh4CookieOffsets, Seh4Function, Seh4Registration, Seh4ScopeTable,
    SehHandlerCall, SehMetadataDiagnostic, SehScopeError, SehScopeRecord, SehStateWrite,
};
use precision_static_analysis::StaticAnalysis;

fn registration() -> Seh4Registration {
    Seh4Registration::builder()
        .entry(VirtualAddress::new(0))
        .descriptor(VirtualAddress::new(u64::MAX))
        .handler(VirtualAddress::new(u64::MAX))
        .instruction(VirtualAddress::new(0))
        .try_level_displacement(i32::MIN)
        .build()
}

#[test]
fn helper_presence_and_full_width_fields_survive_both_codecs() {
    for address in [0, u64::MAX] {
        for stores_gs_cookie in [false, true] {
            let mut registration = registration();
            registration.helper = Some(
                precision_msvc::Seh4RegistrationHelper::builder()
                    .entry(VirtualAddress::new(address))
                    .registration_instruction(VirtualAddress::new(address))
                    .stack_allocation_bytes(if address == 0 { 0 } else { u32::MAX })
                    .security_cookie(VirtualAddress::new(address))
                    .stores_gs_cookie(stores_gs_cookie)
                    .build(),
            );
            let projected = SehMapping::registration(registration);
            let helper = projected.helper.as_option().unwrap();
            assert_eq!(helper.entry, address);
            assert_eq!(helper.registration_instruction, address);
            assert_eq!(
                helper.stack_allocation_bytes,
                if address == 0 { 0 } else { u32::MAX }
            );
            assert_eq!(helper.security_cookie, address);
            assert_eq!(helper.stores_gs_cookie, stores_gs_cookie);
            survives(&projected);
            let report = StaticAnalysis::builder()
                .functions(Vec::new())
                .references(Vec::new())
                .diagnostics(Vec::new())
                .seh_registrations(vec![registration])
                .build();
            let response = StaticMapping::analysis_borrowed(&report, "input", "decoder");
            assert_eq!(response.seh_registrations, [projected]);
            survives(&response);
        }
    }
    let inline = SehMapping::registration(registration());
    assert!(inline.helper.as_option().is_none());
    survives(&inline);
}

#[test]
fn frame_scope_and_observation_fields_preserve_extremes_and_optional_presence_in_both_codecs() {
    for filter in [
        None,
        Some(VirtualAddress::new(0)),
        Some(VirtualAddress::new(u64::MAX)),
    ] {
        let function = Seh4Function::builder()
            .registration(registration())
            .table(
                Seh4ScopeTable::builder()
                    .descriptor(VirtualAddress::new(u64::MAX))
                    .cookies(
                        Seh4CookieOffsets::builder()
                            .gs_cookie(i32::MIN)
                            .gs_cookie_xor(i32::MAX)
                            .eh_cookie(-2)
                            .eh_cookie_xor(0)
                            .build(),
                    )
                    .observed_states(vec![0, u32::MAX])
                    .records(vec![
                        SehScopeRecord::builder()
                            .index(u32::MAX)
                            .enclosing_level(i32::MIN)
                            .maybe_filter(filter)
                            .handler(VirtualAddress::new(0))
                            .build(),
                    ])
                    .build(),
            )
            .state_writes(vec![
                SehStateWrite::builder()
                    .instruction(VirtualAddress::new(u64::MAX))
                    .state(i32::MIN)
                    .build(),
            ])
            .handler_calls(vec![
                SehHandlerCall::builder()
                    .instruction(VirtualAddress::new(0))
                    .import_slot(VirtualAddress::new(u64::MAX))
                    .build(),
            ])
            .build();
        let projected = SehMapping::function(&function);
        let frame = projected.registration.as_option().unwrap().clone();
        assert_eq!(frame.entry, 0);
        assert_eq!(frame.descriptor, u64::MAX);
        assert_eq!(frame.handler, u64::MAX);
        assert_eq!(frame.instruction, 0);
        assert_eq!(frame.try_level_displacement, i32::MIN);
        let table = projected.table.as_option().unwrap();
        assert_eq!(table.descriptor, u64::MAX);
        let cookies = table.cookies.as_option().unwrap();
        assert_eq!(
            (
                cookies.gs_cookie,
                cookies.gs_cookie_xor,
                cookies.eh_cookie,
                cookies.eh_cookie_xor
            ),
            (i32::MIN, i32::MAX, -2, 0)
        );
        assert_eq!(table.observed_states, [0, u32::MAX]);
        let record = table.records.first().unwrap();
        assert_eq!(record.index, u32::MAX);
        assert_eq!(record.enclosing_level, i32::MIN);
        assert_eq!(record.filter, filter.map(VirtualAddress::get));
        assert_eq!(record.handler, Some(0));
        assert_eq!(projected.state_writes.first().unwrap().state, i32::MIN);
        assert_eq!(
            projected.state_writes.first().unwrap().instruction,
            u64::MAX
        );
        assert_eq!(projected.handler_calls.first().unwrap().instruction, 0);
        assert_eq!(
            projected.handler_calls.first().unwrap().import_slot,
            u64::MAX
        );
        survives(&projected);
        let report = StaticAnalysis::builder()
            .functions(Vec::new())
            .references(Vec::new())
            .diagnostics(Vec::new())
            .seh_registrations(vec![registration()])
            .seh_functions(vec![function])
            .build();
        let response = StaticMapping::analysis_borrowed(&report, "input", "decoder");
        assert_eq!(response.seh_functions, [projected]);
        assert_eq!(response.seh_registrations, [frame]);
        survives(&response);
    }
}

fn refusal_cases() -> [SehScopeError; 6] {
    [
        SehScopeError::UnsupportedMachine { machine: u16::MAX },
        SehScopeError::RecordAddressOverflow {
            descriptor: VirtualAddress::new(u64::MAX),
            index: u32::MAX,
        },
        SehScopeError::InvalidEnclosingLevel {
            descriptor: VirtualAddress::new(u64::MAX),
            index: 0,
            level: i32::MIN,
        },
        SehScopeError::EnclosingOrder {
            descriptor: VirtualAddress::new(0),
            index: u32::MAX,
            enclosing: u32::MAX,
        },
        SehScopeError::InvalidTryLevel {
            instruction: VirtualAddress::new(u64::MAX),
            level: i32::MIN,
        },
        SehScopeError::Mapping(MsvcMetadataError::Unmapped {
            address: VirtualAddress::new(u64::MAX),
            bytes: usize::MAX,
        }),
    ]
}

#[test]
fn every_scope_refusal_preserves_its_distinct_fields_and_mapping_cause_in_both_codecs() {
    use wire::__buffa::oneof::static_seh_failure::Cause;
    for error in refusal_cases() {
        let diagnostic = SehMetadataDiagnostic::builder()
            .registration(registration())
            .cause(error)
            .state_writes(vec![
                SehStateWrite::builder()
                    .instruction(VirtualAddress::new(u64::MAX))
                    .state(i32::MIN)
                    .build(),
            ])
            .handler_calls(vec![
                SehHandlerCall::builder()
                    .instruction(VirtualAddress::new(0))
                    .import_slot(VirtualAddress::new(u64::MAX))
                    .build(),
            ])
            .build();
        let projected = SehMapping::diagnostic(&diagnostic);
        match projected
            .failure
            .as_option()
            .unwrap()
            .cause
            .as_ref()
            .unwrap()
        {
            Cause::UnsupportedMachine(machine) => assert_eq!(*machine, u32::from(u16::MAX)),
            Cause::RecordAddressOverflow(record) => {
                assert_eq!((record.descriptor, record.index), (u64::MAX, u32::MAX));
            }
            Cause::InvalidEnclosingLevel(record) => assert_eq!(
                (record.descriptor, record.index, record.level),
                (u64::MAX, 0, i32::MIN)
            ),
            Cause::EnclosingOrder(record) => assert_eq!(
                (record.descriptor, record.index, record.enclosing),
                (0, u32::MAX, u32::MAX)
            ),
            Cause::InvalidTryLevel(state) => {
                assert_eq!((state.instruction, state.level), (u64::MAX, i32::MIN));
            }
            Cause::Mapping(mapping) => {
                assert_eq!(mapping.address, u64::MAX);
                let wire::__buffa::oneof::static_msvc_diagnostic::Cause::Unmapped(unmapped) =
                    mapping.cause.as_ref().unwrap()
                else {
                    panic!("original unmapped source required")
                };
                assert_eq!(unmapped.address, u64::MAX);
                assert_eq!(unmapped.byte_count, usize::MAX as u64);
            }
        }
        assert_eq!(
            projected
                .registration
                .as_option()
                .unwrap()
                .try_level_displacement,
            i32::MIN
        );
        assert_eq!(projected.state_writes.first().unwrap().state, i32::MIN);
        assert_eq!(
            projected.handler_calls.first().unwrap().import_slot,
            u64::MAX
        );
        survives(&projected);
        let report = StaticAnalysis::builder()
            .functions(Vec::new())
            .references(Vec::new())
            .diagnostics(Vec::new())
            .seh_diagnostics(vec![diagnostic])
            .build();
        let response = StaticMapping::analysis_borrowed(&report, "input", "decoder");
        assert_eq!(response.seh_diagnostics, [projected]);
        survives(&response);
    }
}
