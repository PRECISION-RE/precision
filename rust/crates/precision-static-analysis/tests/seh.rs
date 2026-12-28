//! Scope discovery from typed frame registration and actual handler calls.

use precision_binary_model::VirtualAddress;
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::{msvc_seh4_helper_image, msvc_seh4_image};
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_msvc::{SehScopeError, SehStateWrite};
use precision_msvc_pelite::PeliteMsvcMetadata;
use precision_pass_host::{Pass, PassBudget, PassIdentity};
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{RecursiveAnalysis, SeedOrigin, StaticAnalysis};

fn analyze(
    bytes: &[u8],
    entries: &[VirtualAddress],
) -> Result<StaticAnalysis, Box<dyn std::error::Error>> {
    let bounds = ResourceBounds::default();
    let image = ObjectLoader.load(bytes, &bounds)?;
    let pass = RecursiveAnalysis::builder()
        .identity(PassIdentity::built_in("test-seh-roots")?)
        .decoder(&IcedDecoder)
        .msvc_metadata(&PeliteMsvcMetadata)
        .image(&image)
        .bytes(bytes)
        .additional_entries(entries)
        .build();
    let context = precision_fixtures::checked_pass_context(&bounds, pass.resource_declarations());
    Ok(pass.run_with_budget(&mut PassBudget::new(&context))?)
}

#[test]
fn helper_callers_keep_local_states_and_scope_roots_before_interior_patterns() {
    for stores_gs_cookie in [false, true] {
        for reachable in [false, true] {
            let mut bytes = msvc_seh4_helper_image(stores_gs_cookie);
            if !reachable {
                bytes[0x200..0x206].fill(0xcc);
                bytes[0x200] = 0xc3;
            }
            let analysis = analyze(&bytes, &[]).unwrap();
            assert_eq!(analysis.seh_functions.len(), 1);
            assert!(analysis.seh_diagnostics.is_empty());
            let frame = &analysis.seh_functions[0];
            assert_eq!(frame.registration.entry, VirtualAddress::new(0x0040_1010));
            assert_eq!(
                frame.registration.instruction,
                VirtualAddress::new(0x0040_1017)
            );
            assert_eq!(
                frame.registration.helper.unwrap().stores_gs_cookie,
                stores_gs_cookie
            );
            assert_eq!(
                frame.state_writes,
                [
                    SehStateWrite::builder()
                        .instruction(VirtualAddress::new(0x0040_101c))
                        .state(0)
                        .build(),
                    SehStateWrite::builder()
                        .instruction(VirtualAddress::new(0x0040_10b0))
                        .state(-2)
                        .build(),
                ]
            );
            assert_eq!(
                frame.handler_calls[0].instruction,
                VirtualAddress::new(0x0040_1090)
            );
            for target in [0x0040_1080, 0x0040_10a0] {
                let function = analysis
                    .functions
                    .iter()
                    .find(|function| function.entry == VirtualAddress::new(target))
                    .unwrap();
                assert!(
                    function
                        .evidence
                        .iter()
                        .any(|evidence| evidence.origin == SeedOrigin::SehScope)
                );
                assert!(
                    !analysis
                        .references
                        .iter()
                        .any(|edge| edge.target == Some(function.entry)
                            && edge.kind == precision_static_analysis::EdgeKind::Call)
                );
            }
            assert!(
                analysis
                    .references
                    .iter()
                    .any(|edge| edge.source == VirtualAddress::new(0x0040_1017)
                        && edge.target == Some(VirtualAddress::new(0x0040_1030))
                        && edge.kind == precision_static_analysis::EdgeKind::Call)
            );
            assert!(
                !analysis
                    .functions
                    .iter()
                    .any(|function| function.entry == VirtualAddress::new(0x0040_1082))
            );
            if !reachable {
                let function = analysis
                    .functions
                    .iter()
                    .find(|function| function.entry == VirtualAddress::new(0x0040_1010))
                    .unwrap();
                assert!(
                    function
                        .evidence
                        .iter()
                        .any(|evidence| evidence.origin == SeedOrigin::SehHelper
                            && evidence.source == Some(VirtualAddress::new(0x0040_1030)))
                );
            }
        }
    }
}

#[test]
fn refusals_are_ordered_by_frame_entry_across_separate_discovery_rounds() {
    let mut bytes = msvc_seh4_image();
    bytes.copy_within(0x220..0x24b, 0x2c0);
    bytes[0x201..0x205].copy_from_slice(&0xbb_i32.to_le_bytes());
    bytes[0x2ea] = 0xc5;
    bytes[0x3b0..0x3b4].copy_from_slice(&(-3_i32).to_le_bytes());
    let analysis = analyze(&bytes, &[]).unwrap();
    assert_eq!(
        analysis
            .seh_diagnostics
            .iter()
            .map(|diagnostic| diagnostic.registration.entry.get())
            .collect::<Vec<_>>(),
        [0x0040_1020, 0x0040_10c0]
    );
    for diagnostic in &analysis.seh_diagnostics {
        assert!(matches!(
            diagnostic.cause,
            SehScopeError::InvalidEnclosingLevel {
                index: 0,
                level: -3,
                ..
            }
        ));
        let active = SehStateWrite::builder()
            .instruction(VirtualAddress::new(
                diagnostic.registration.entry.get() + 0x22,
            ))
            .state(0)
            .build();
        let terminal = SehStateWrite::builder()
            .instruction(VirtualAddress::new(0x0040_10b0))
            .state(-2)
            .build();
        let expected = if active.instruction < terminal.instruction {
            [active, terminal]
        } else {
            [terminal, active]
        };
        assert_eq!(diagnostic.state_writes, expected);
        assert_eq!(diagnostic.handler_calls.len(), 1);
        assert_eq!(
            diagnostic.handler_calls[0].instruction,
            VirtualAddress::new(0x0040_1060)
        );
    }
}

#[test]
fn actual_frame_states_and_handler_calls_seed_scope_roots_without_fabricated_calls() {
    let bytes = msvc_seh4_image();
    let analysis = analyze(&bytes, &[]).unwrap();
    assert_eq!(analysis.seh_functions.len(), 1);
    assert!(analysis.seh_diagnostics.is_empty());
    let function = analysis.seh_functions.first().unwrap();
    assert_eq!(
        function.registration.entry,
        VirtualAddress::new(0x0040_1020)
    );
    assert_eq!(
        function.registration.instruction,
        VirtualAddress::new(0x0040_103c)
    );
    assert_eq!(function.registration.try_level_displacement, -4);
    assert_eq!(function.table.observed_states, [0]);
    assert_eq!(
        function.state_writes,
        [
            SehStateWrite::builder()
                .instruction(VirtualAddress::new(0x0040_1042))
                .state(0)
                .build(),
            SehStateWrite::builder()
                .instruction(VirtualAddress::new(0x0040_10b0))
                .state(-2)
                .build(),
        ]
    );
    assert_eq!(function.handler_calls.len(), 1);
    let call = function.handler_calls.first().unwrap();
    assert_eq!(call.instruction, VirtualAddress::new(0x0040_1060));
    assert_eq!(call.import_slot, VirtualAddress::new(0x0040_1150));
    for entry in [0x0040_1080, 0x0040_10a0] {
        let candidate = analysis
            .functions
            .iter()
            .find(|candidate| candidate.entry == VirtualAddress::new(entry))
            .unwrap();
        assert!(
            candidate
                .evidence
                .iter()
                .any(|evidence| evidence.origin == SeedOrigin::SehScope
                    && evidence.source == Some(VirtualAddress::new(0x0040_11a0)))
        );
        assert!(
            !analysis
                .references
                .iter()
                .any(|edge| edge.target == Some(candidate.entry)
                    && matches!(
                        edge.kind,
                        precision_static_analysis::EdgeKind::Call
                            | precision_static_analysis::EdgeKind::IndirectCall
                    ))
        );
    }
    assert!(
        !analysis
            .functions
            .iter()
            .any(|candidate| candidate.entry == VirtualAddress::new(0x0040_1082))
    );
    let encoded = serde_json::to_vec(&analysis).unwrap();
    let restored: StaticAnalysis = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(restored.seh_functions, analysis.seh_functions);
}

#[test]
fn unreachable_frame_scopes_are_decoded_before_deferred_interior_patterns() {
    let mut bytes = msvc_seh4_image();
    bytes.get_mut(0x200..0x206).unwrap().fill(0xcc);
    *bytes.get_mut(0x200).unwrap() = 0xc3;
    let analysis = analyze(&bytes, &[]).unwrap();
    assert_eq!(analysis.seh_functions.len(), 1);
    for entry in [0x0040_1080, 0x0040_10a0] {
        assert!(
            analysis
                .functions
                .iter()
                .any(|candidate| candidate.entry == VirtualAddress::new(entry))
        );
    }
    assert!(
        !analysis
            .functions
            .iter()
            .any(|candidate| candidate.entry == VirtualAddress::new(0x0040_1082))
    );
}

#[test]
fn a_common_import_name_without_an_actual_handler_call_does_not_identify_a_table() {
    let mut bytes = msvc_seh4_image();
    *bytes.get_mut(0x260).unwrap() = 0xc3;
    let analysis = analyze(&bytes, &[]).unwrap();
    assert_eq!(
        analysis.seh_functions,
        Vec::<precision_msvc::Seh4Function>::new()
    );
    assert_eq!(analysis.seh_registrations.len(), 1);
    assert_eq!(
        analysis.seh_registrations.first().unwrap().descriptor,
        VirtualAddress::new(0x0040_11a0)
    );
    assert!(analysis.seh_diagnostics.is_empty());
    assert!(
        !analysis
            .functions
            .iter()
            .flat_map(|candidate| &candidate.evidence)
            .any(|evidence| evidence.origin == SeedOrigin::SehScope)
    );
}

#[test]
fn scope_roots_exclude_their_own_known_metadata_and_preserve_explicit_overlaps() {
    for target in [0x0040_11a4_u32, 0x0040_11b0] {
        let mut bytes = msvc_seh4_image();
        bytes
            .get_mut(0x3b4..0x3b8)
            .unwrap()
            .copy_from_slice(&target.to_le_bytes());
        let address = VirtualAddress::new(u64::from(target));
        let automatic = analyze(&bytes, &[]).unwrap();
        assert!(
            !automatic
                .functions
                .iter()
                .any(|candidate| candidate.entry == address)
        );
        let explicit = analyze(&bytes, &[address]).unwrap();
        let candidate = explicit
            .functions
            .iter()
            .find(|candidate| candidate.entry == address)
            .unwrap();
        assert!(
            candidate
                .evidence
                .iter()
                .any(|evidence| evidence.origin == SeedOrigin::User)
        );
        assert!(
            candidate
                .evidence
                .iter()
                .any(|evidence| evidence.origin == SeedOrigin::SehScope)
        );
    }
}

#[test]
fn states_on_both_branch_paths_merge_with_terminal_transitions_and_shared_ancestry() {
    let mut bytes = msvc_seh4_image();
    bytes
        .get_mut(0x249..0x24b)
        .unwrap()
        .copy_from_slice(&[0x75, 0x75]);
    bytes
        .get_mut(0x24b..0x254)
        .unwrap()
        .copy_from_slice(&[0xc7, 0x45, 0xfc, 1, 0, 0, 0, 0xeb, 0x5c]);
    bytes
        .get_mut(0x2c0..0x2c9)
        .unwrap()
        .copy_from_slice(&[0xc7, 0x45, 0xfc, 2, 0, 0, 0, 0xeb, 0xe7]);
    for (index, word) in [0_u32, 0, 0x0040_10a0, 0, 0x0040_1080, 0]
        .into_iter()
        .enumerate()
    {
        let offset = 0x3bc + index * size_of::<u32>();
        bytes
            .get_mut(offset..offset + size_of::<u32>())
            .unwrap()
            .copy_from_slice(&word.to_le_bytes());
    }
    let analysis = analyze(&bytes, &[]).unwrap();
    let function = analysis.seh_functions.first().unwrap();
    assert_eq!(function.table.observed_states, [0, 1, 2]);
    assert_eq!(
        function
            .table
            .records
            .iter()
            .map(|record| record.index)
            .collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert_eq!(
        function
            .state_writes
            .iter()
            .map(|write| write.state)
            .collect::<Vec<_>>(),
        [0, 1, -2, 2]
    );
    for target in [0x0040_1080, 0x0040_10a0] {
        assert_eq!(
            analysis
                .functions
                .iter()
                .filter(|candidate| candidate.entry == VirtualAddress::new(target))
                .count(),
            1
        );
    }
}

#[test]
fn malformed_scope_and_state_causes_remain_separate_and_do_not_abort_other_roots() {
    for (offset, value) in [(0x3b0, -3_i32), (0x245, -1_i32)] {
        let mut bytes = msvc_seh4_image();
        bytes
            .get_mut(offset..offset + size_of::<i32>())
            .unwrap()
            .copy_from_slice(&value.to_le_bytes());
        let analysis = analyze(&bytes, &[]).unwrap();
        assert_eq!(analysis.seh_diagnostics.len(), 1);
        let diagnostic = analysis.seh_diagnostics.first().unwrap();
        assert_eq!(
            diagnostic.registration.entry,
            VirtualAddress::new(0x0040_1020)
        );
        assert_eq!(
            diagnostic
                .state_writes
                .iter()
                .map(|write| write.state)
                .collect::<Vec<_>>(),
            [if value == -3 { 0 } else { -1 }, -2]
        );
        assert_eq!(diagnostic.handler_calls.len(), 1);
        assert!(matches!(
            &diagnostic.cause,
            SehScopeError::InvalidEnclosingLevel { level: -3, .. }
                | SehScopeError::InvalidTryLevel { level: -1, .. }
        ));
        assert!(
            analysis
                .functions
                .iter()
                .any(|candidate| candidate.entry == VirtualAddress::new(0x0040_1000))
        );
        let encoded = serde_json::to_value(&analysis).unwrap();
        let restored: StaticAnalysis = serde_json::from_value(encoded.clone()).unwrap();
        assert_eq!(serde_json::to_value(&restored).unwrap(), encoded);
    }
}

#[test]
fn import_bytes_and_instruction_interiors_are_not_roots_but_explicit_overlaps_survive() {
    for target in [0x0040_1026_u32, 0x0040_1150] {
        let mut bytes = msvc_seh4_image();
        bytes
            .get_mut(0x3b4..0x3b8)
            .unwrap()
            .copy_from_slice(&target.to_le_bytes());
        let address = VirtualAddress::new(u64::from(target));
        let automatic = analyze(&bytes, &[]).unwrap();
        assert!(
            !automatic
                .functions
                .iter()
                .any(|candidate| candidate.entry == address)
        );
        let explicit = analyze(&bytes, &[address]).unwrap();
        let candidate = explicit
            .functions
            .iter()
            .find(|candidate| candidate.entry == address)
            .unwrap();
        assert!(
            candidate
                .evidence
                .iter()
                .any(|evidence| evidence.origin == SeedOrigin::User)
        );
        assert!(
            candidate
                .evidence
                .iter()
                .any(|evidence| evidence.origin == SeedOrigin::SehScope)
        );
    }
}
