//! The analysis operations through the Connect codec: what the loader and the decoders read arrives on the wire.

use buffa::Message;
use connectrpc::ErrorCode;
use precision_contract::precision::analysis::v1::{
    DisassembleLinearRequest, ExplanationClass, InputRequest, InstructionLine, Machine,
    SectionRequest,
};
use precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS;

use crate::support::{Harness, code_of, human};

fn input_request(input: &str) -> InputRequest {
    InputRequest {
        input: input.to_owned(),
        ..InputRequest::default()
    }
}

fn disassembly_request(input: &str, section: &str) -> DisassembleLinearRequest {
    DisassembleLinearRequest {
        input: input.to_owned(),
        section: section.to_owned(),
        ..DisassembleLinearRequest::default()
    }
}

fn section_request(input: &str, section: &str) -> SectionRequest {
    SectionRequest {
        input: input.to_owned(),
        section: section.to_owned(),
        ..SectionRequest::default()
    }
}

#[tokio::test]
async fn loading_an_input_reports_its_machine_base_entry_and_counts() {
    let harness = Harness::new();
    let (path, identity) = harness.directory.write_small_image("small.exe");

    let response = harness
        .analysis(&human("cli", "alice"))
        .load_input(
            precision_contract::precision::analysis::v1::LoadInputRequest {
                path: path.to_str().unwrap().to_owned(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .into_owned();

    assert_eq!(response.input, identity.to_string());
    assert_eq!(response.machine.as_known(), Some(Machine::MACHINE_I386));
    assert_eq!(response.image_base, 0x0040_0000);
    assert_eq!(response.entry_point, Some(SMALL_IMAGE_TEXT_ADDRESS));
    assert_eq!(response.section_count, 1);
    assert_eq!(response.imported_module_count, 0);
    assert_eq!(response.relocation_count, 0);
}

#[tokio::test]
async fn the_sections_arrive_with_their_ranges_and_rights() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;

    let sections = harness
        .analysis(&who)
        .list_sections(input_request(&input))
        .await
        .unwrap()
        .into_owned()
        .sections;

    assert_eq!(sections.len(), 1);
    let text = &sections[0];
    assert_eq!(text.name, ".text");
    assert_eq!(text.start_address, SMALL_IMAGE_TEXT_ADDRESS);
    assert_eq!(text.file_offset, Some(0x200));
    assert_eq!(text.file_length, Some(0x200));
    assert!(text.readable && text.executable && !text.writable);
}

#[tokio::test]
async fn an_image_without_imports_exports_relocations_tls_or_configuration_reports_their_absence() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;
    let client = harness.analysis(&who);

    let imports = client
        .list_imports(input_request(&input))
        .await
        .unwrap()
        .into_owned();
    let exports = client
        .list_exports(input_request(&input))
        .await
        .unwrap()
        .into_owned();
    let relocations = client
        .list_relocations(input_request(&input))
        .await
        .unwrap()
        .into_owned();
    let tls = client
        .get_tls_directory(input_request(&input))
        .await
        .unwrap()
        .into_owned();
    let configuration = client
        .get_load_configuration(input_request(&input))
        .await
        .unwrap()
        .into_owned();

    assert_eq!(imports.modules.len(), 0);
    assert!(!exports.table.is_set());
    assert_eq!(relocations.relocations.len(), 0);
    assert!(!tls.directory.is_set());
    assert!(!configuration.configuration.is_set());
}

#[tokio::test]
async fn the_linear_disassembly_arrives_as_lines_and_relative_semantic_tokens() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;

    let response = harness
        .analysis(&who)
        .disassemble_linear(disassembly_request(&input, ".text"))
        .await
        .unwrap()
        .into_owned();

    assert_eq!(response.start_address, SMALL_IMAGE_TEXT_ADDRESS);
    assert_eq!(response.byte_count, 0x200);
    let first = &response.lines[0];
    assert_eq!(first.address, SMALL_IMAGE_TEXT_ADDRESS);
    assert_eq!(first.bytes, [0x55]);
    assert!(first.text.starts_with("push"), "{}", first.text);
    assert!(
        response.lines[3].text.starts_with("ret"),
        "{:?}",
        response.lines[3]
    );
    // Five integers per token, as LSP 3.18 encodes them.
    assert_eq!(first.tokens.len() % 5, 0);
    assert_ne!(first.tokens.len(), 0);
    assert_ne!(response.legend.token_types.len(), 0);
}

/// Every line of the disassembly of the code of `input`, page by page of `page_size` within `max_page_bytes`.
async fn walk_disassembly(
    harness: &Harness,
    input: &str,
    page_size: i32,
    max_page_bytes: Option<u64>,
) -> Vec<InstructionLine> {
    let mut lines = Vec::new();
    let mut page_token = String::new();
    loop {
        let page = harness
            .analysis(&human("cli", "alice"))
            .disassemble_linear(DisassembleLinearRequest {
                page_size,
                page_token,
                max_page_bytes,
                ..disassembly_request(input, ".text")
            })
            .await
            .unwrap()
            .into_owned();
        assert!(page.lines.len() <= usize::try_from(page_size).unwrap());
        // The byte bound of a page counts the binary codec of this client.
        if let Some(cap) = max_page_bytes {
            assert!(page.encode_to_vec().len() as u64 <= cap);
        }
        assert_eq!(page.refusals.len(), 0);
        lines.extend(page.lines);
        if page.next_page_token.is_empty() {
            return lines;
        }
        page_token = page.next_page_token;
    }
}

#[tokio::test]
async fn the_pages_of_a_disassembly_are_its_whole_within_their_bounds() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;
    let whole = harness
        .analysis(&who)
        .disassemble_linear(DisassembleLinearRequest {
            page_size: 1000,
            ..disassembly_request(&input, ".text")
        })
        .await
        .unwrap()
        .into_owned();
    assert_eq!(whole.next_page_token, "", "the fixture fits one page");

    assert_eq!(
        walk_disassembly(&harness, &input, 7, None).await,
        whole.lines
    );
    assert_eq!(
        walk_disassembly(&harness, &input, 1000, Some(1500)).await,
        whole.lines
    );
}

#[tokio::test]
async fn a_token_of_a_disassembly_continues_its_own_section_alone() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;
    let first = harness
        .analysis(&who)
        .disassemble_linear(DisassembleLinearRequest {
            page_size: 2,
            ..disassembly_request(&input, ".text")
        })
        .await
        .unwrap()
        .into_owned();

    let other = harness
        .analysis(&who)
        .disassemble_linear(DisassembleLinearRequest {
            page_token: first.next_page_token,
            ..disassembly_request(&input, ".rsrc")
        })
        .await;
    let invented = harness
        .analysis(&who)
        .disassemble_linear(DisassembleLinearRequest {
            page_token: "zz".to_owned(),
            ..disassembly_request(&input, ".text")
        })
        .await;

    assert_eq!(code_of(other), ErrorCode::Aborted);
    assert_eq!(code_of(invented), ErrorCode::InvalidArgument);
}

#[tokio::test]
async fn the_decoder_comparison_counts_every_class_and_names_both_decoders() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;

    let response = harness
        .analysis(&who)
        .compare_decoders(section_request(&input, ".text"))
        .await
        .unwrap()
        .into_owned();

    assert_ne!(response.primary_decoder, response.secondary_decoder);
    assert!(response.positions >= 4);
    let unexplained = response
        .counts
        .iter()
        .find(|count| {
            count.explanation.as_known() == Some(ExplanationClass::EXPLANATION_CLASS_UNSPECIFIED)
        })
        .unwrap();
    assert_eq!(unexplained.count, 0);
    assert_eq!(response.disagreements.len(), 0);
}

#[tokio::test]
async fn an_input_that_was_not_loaded_is_not_found() {
    let harness = Harness::new();

    let result = harness
        .analysis(&human("cli", "alice"))
        .list_sections(input_request(&"0".repeat(64)))
        .await;

    assert_eq!(code_of(result), ErrorCode::NotFound);
}

#[tokio::test]
async fn a_section_the_image_does_not_have_is_not_found() {
    let harness = Harness::new();
    let who = human("cli", "alice");
    let input = harness.load_small_image(&who).await;

    let result = harness
        .analysis(&who)
        .disassemble_linear(disassembly_request(&input, ".rsrc"))
        .await;

    assert_eq!(code_of(result), ErrorCode::NotFound);
}

#[tokio::test]
async fn a_file_the_loader_refuses_is_an_invalid_argument_that_names_the_pass() {
    let harness = Harness::new();
    let garbage = harness.directory.root().join("garbage.bin");
    std::fs::write(&garbage, b"this is not an executable").unwrap();

    let error = harness
        .analysis(&human("cli", "alice"))
        .load_input(
            precision_contract::precision::analysis::v1::LoadInputRequest {
                path: garbage.to_str().unwrap().to_owned(),
                ..Default::default()
            },
        )
        .await
        .err()
        .unwrap();

    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(
        error
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("load-input"),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_missing_file_is_not_found() {
    let harness = Harness::new();

    let result = harness
        .analysis(&human("cli", "alice"))
        .load_input(
            precision_contract::precision::analysis::v1::LoadInputRequest {
                path: harness
                    .directory
                    .root()
                    .join("missing.exe")
                    .to_str()
                    .unwrap()
                    .to_owned(),
                ..Default::default()
            },
        )
        .await;

    assert_eq!(code_of(result), ErrorCode::NotFound);
}
