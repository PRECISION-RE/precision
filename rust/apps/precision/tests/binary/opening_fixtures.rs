use std::fs;

use crate::support::{BinaryProject, text_address};

pub(crate) fn prepare_opening_refusals(project: &BinaryProject) -> String {
    let input = project.load_small_image();
    project.succeed(&[
        "--author",
        "alice",
        "rename-function",
        "--element-input",
        &input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        &text_address(),
        "--new-name",
        "retained_entry",
    ]);
    let original = project.entity_files();
    assert_eq!(original.len(), 1);
    fs::write(&original[0], b"malformed claim\n").unwrap();

    let sibling = BinaryProject::new();
    assert_eq!(sibling.load_small_image(), input);
    sibling.succeed(&[
        "--author",
        "bob",
        "rename-function",
        "--element-input",
        &input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        "0x401001",
        "--new-name",
        "imported_sibling",
    ]);
    let sibling_files = sibling.entity_files();
    assert_eq!(sibling_files.len(), 1);
    let relative = sibling_files[0].strip_prefix(sibling.root()).unwrap();
    let destination = project.root().join(relative);
    fs::create_dir_all(destination.parent().unwrap()).unwrap();
    fs::copy(&sibling_files[0], destination).unwrap();
    input
}

pub(crate) fn assert_opening_refusal(diagnostics: &str) {
    assert!(
        diagnostics.contains("warning: project file precision/entities/"),
        "{diagnostics}"
    );
    assert!(diagnostics.contains("was refused:"), "{diagnostics}");
    assert!(
        diagnostics.contains("not a canonical entity record"),
        "{diagnostics}"
    );
    assert!(diagnostics.contains("expected value"), "{diagnostics}");
    assert_eq!(
        diagnostics.matches("was refused:").count(),
        1,
        "{diagnostics}"
    );
}

pub(crate) fn assert_admitted_facts(project: &BinaryProject, input: &str) {
    for (address, expected) in [
        (text_address(), "retained_entry"),
        ("0x401001".to_owned(), "imported_sibling"),
    ] {
        let annotation: serde_json::Value = serde_json::from_str(&project.succeed(&[
            "annotations",
            "--element-input",
            input,
            "--element-stage",
            "runtime-image",
            "--element-address",
            &address,
        ]))
        .unwrap();
        assert_eq!(annotation["primary"]["name"], expected);
    }
}
