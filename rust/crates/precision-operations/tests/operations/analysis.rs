//! Linear disassembly and the comparison of the two decoders over a section of a loaded input.

use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_disassembly::InstructionLine;
use precision_operations::OperationError;

use crate::support::{
    CODE, PAGE_LINES, RAW_SECTION_BYTES, SMALL_PAGE_LINES, Workspace, code_address, human,
};

#[test]
fn prior_typed_stop_does_not_register_or_cache_an_input() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let (path, identity) = workspace.write_image("stopped.exe");
    let sequence = operations.project().journal().last_sequence().unwrap();
    let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            operations.load_input(&path, &human("cli", "alice")),
            Ok(std::ops::ControlFlow::Break(()))
        ));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(matches!(
        stopped,
        Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted
    ));
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        sequence
    );
    assert!(matches!(
        operations.image(identity),
        Err(OperationError::InputNotLoaded { .. })
    ));
}

#[test]
fn the_linear_disassembly_of_the_code_lists_each_instruction_with_semantic_tokens() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let (path, identity) = workspace.write_image("small.exe");
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");

    let result = operations
        .disassemble_linear(identity, ".text", None, PAGE_LINES)
        .unwrap()
        .continue_value()
        .expect("disassembly completed");

    assert_eq!(result.start().get(), code_address());
    // The section holds its code, then the zeros that pad it to the file alignment.
    assert_eq!(result.byte_count(), RAW_SECTION_BYTES);
    let lines = result.lines();
    assert!(lines[0].text().starts_with("push"), "{lines:?}");
    assert!(lines[1].text().starts_with("mov"), "{lines:?}");
    assert!(lines[2].text().starts_with("pop"), "{lines:?}");
    assert!(lines[3].text().starts_with("ret"), "{lines:?}");
    assert!(lines.len() > CODE.len());
    assert_ne!(lines[0].tokens().len(), 0);
}

#[test]
fn the_pages_of_a_disassembly_are_its_whole_and_each_holds_its_limit_at_most() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let (path, identity) = workspace.write_image("small.exe");
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let page = |after, limit| {
        operations
            .disassemble_linear(identity, ".text", after, limit)
            .unwrap()
            .continue_value()
            .expect("disassembly completed")
            .into_lines()
    };
    let whole = page(None, PAGE_LINES);
    assert!(whole.len() < PAGE_LINES, "the fixture fits one page");

    let mut walked = Vec::new();
    let mut after = None;
    loop {
        let lines = page(after, SMALL_PAGE_LINES);
        assert!(lines.len() <= SMALL_PAGE_LINES);
        let Some(last) = lines.last() else {
            break;
        };
        after = Some(last.address());
        walked.extend(lines);
    }

    assert_eq!(walked, whole);
    assert_eq!(
        page(whole.last().map(InstructionLine::address), PAGE_LINES),
        []
    );
    assert_eq!(page(Some(VirtualAddress::new(0)), PAGE_LINES), []);
}

#[test]
fn a_section_the_image_does_not_have_is_a_typed_error() {
    use precision_disassembly::SectionCodeError;
    use std::error::Error;

    let workspace = Workspace::new();
    let operations = workspace.operations();
    let (path, identity) = workspace.write_image("small.exe");
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");

    let sequence = operations.project().journal().last_sequence().unwrap();
    for error in [
        operations
            .disassemble_linear(identity, ".rsrc", None, PAGE_LINES)
            .unwrap_err(),
        operations.compare_decoders(identity, ".rsrc").unwrap_err(),
    ] {
        let expected = SectionCodeError::NoSuchSection {
            name: ".rsrc".to_owned(),
        };
        assert!(
            matches!(&error, OperationError::Section(found) if found == &expected),
            "{error:?}"
        );
        assert_eq!(
            error.source().unwrap().downcast_ref::<SectionCodeError>(),
            Some(&expected)
        );
        assert_eq!(error.to_string(), expected.to_string());
        assert!(error.source().unwrap().source().is_none());
    }
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        sequence
    );
    operations
        .disassemble_linear(identity, ".text", None, PAGE_LINES)
        .unwrap()
        .continue_value()
        .expect("disassembly must complete");
    operations
        .compare_decoders(identity, ".text")
        .unwrap()
        .continue_value()
        .expect("decoder comparison must complete");
}

#[test]
fn an_input_that_was_not_loaded_cannot_be_disassembled() {
    let workspace = Workspace::new();
    let operations = workspace.operations();

    let error = operations
        .disassemble_linear(
            InputIdentity::of_content(b"never"),
            ".text",
            None,
            PAGE_LINES,
        )
        .unwrap_err();

    assert!(
        matches!(error, OperationError::InputNotLoaded { .. }),
        "{error:?}"
    );
}

#[test]
fn retained_disassembly_memory_refusal_preserves_typed_causes_and_healthy_siblings() {
    use precision_operations::OperationsConfig;
    use precision_pass_host::{PassFailure, PassFailureKind, PassStop};
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::error::Error;

    let workspace = Workspace::new();
    let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
    let operations = workspace.operations_with(OperationsConfig::builder().bounds(bounds).build());
    let (path, identity) = workspace.write_image("memory-admission.exe");
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let sequence = operations.project().journal().last_sequence().unwrap();
    let refusal = operations
        .disassemble_linear(identity, ".text", None, PAGE_LINES)
        .unwrap_err();
    let failure = refusal
        .source()
        .unwrap()
        .downcast_ref::<PassFailure>()
        .unwrap();
    let kind = failure
        .source()
        .unwrap()
        .downcast_ref::<PassFailureKind>()
        .unwrap();
    let stop = kind.source().unwrap().downcast_ref::<PassStop>().unwrap();
    let resource = stop
        .source()
        .unwrap()
        .downcast_ref::<ResourceBoundError>()
        .unwrap();
    assert!(
        matches!(resource, ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: 4096, attempted } if *attempted > 4096)
    );
    assert_eq!(
        operations.project().journal().last_sequence().unwrap(),
        sequence
    );
    assert_eq!(
        operations
            .image(identity)
            .unwrap()
            .continue_value()
            .expect("image loading completed")
            .image()
            .identity(),
        identity
    );
    drop(operations);
    let lifted = workspace.operations();
    let disassembly = lifted
        .disassemble_linear(identity, ".text", None, PAGE_LINES)
        .unwrap()
        .continue_value()
        .expect("disassembly completed");
    assert_eq!(disassembly.byte_count(), RAW_SECTION_BYTES);
    assert_ne!(disassembly.lines().len(), 0);
    assert_eq!(
        lifted.project().journal().last_sequence().unwrap(),
        sequence
    );
}

#[test]
fn the_two_decoders_agree_on_the_small_function_and_the_comparison_names_them() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let (path, identity) = workspace.write_image("small.exe");
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");

    let result = operations
        .compare_decoders(identity, ".text")
        .unwrap()
        .continue_value()
        .expect("decoder comparison completed");

    assert!(result.report().positions() >= 4);
    assert_eq!(result.report().unexplained().count(), 0);
    assert_ne!(result.primary_decoder(), "");
    assert_ne!(result.primary_decoder(), result.secondary_decoder());
}

#[test]
fn static_analysis_without_a_metadata_provider_keeps_decoder_discovery_available() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let path = workspace.root().join("without-metadata-provider.exe");
    let bytes = precision_fixtures::msvc_rtti_image();
    std::fs::write(&path, &bytes).unwrap();
    let input = InputIdentity::of_content(&bytes);
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let recovered = operations
        .analyze_static(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("static analysis must complete");
    // The entry, and two methods that stand between filler and whose addresses lie in data.
    let entries: Vec<_> = recovered
        .functions
        .iter()
        .map(|function| function.entry.get())
        .collect();
    assert_eq!(entries, [0x0040_1000, 0x0040_1020, 0x0040_1030]);
    assert_eq!(recovered.classes.len(), 0);
    assert_eq!(recovered.virtual_tables.len(), 0);
    assert!(recovered.metadata_diagnostics.is_empty());
}
