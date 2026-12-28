use super::*;

#[test]
fn a_zero_match_success_cannot_impersonate_an_executed_oracle() {
    assert!(matches!(
        parse_receipt("running 0 tests\ntest result: ok"),
        Err(NativeSemanticsError::MissingReceipt)
    ));
    let json = r#"{"version":"1.0.0","digest":"0000000000000000000000000000000000000000000000000000000000000000","fixtures":[]}"#;
    let output = format!("{NATIVE_SEMANTICS_RECEIPT_PREFIX}{json}");
    assert!(matches!(
        parse_receipt(&output),
        Err(NativeSemanticsError::EmptyFixtures)
    ));
    assert!(matches!(
        parse_receipt(&format!("{output}\n{output}")),
        Err(NativeSemanticsError::DuplicateReceipt)
    ));
    assert!(matches!(
        parse_receipt(&format!("{NATIVE_SEMANTICS_RECEIPT_PREFIX}bad")),
        Err(NativeSemanticsError::Receipt(_))
    ));
}

#[test]
fn the_nested_cargo_test_uses_one_explicit_target_directory() {
    let files = WorkspaceFiles::new("workspace");
    let runner = CargoRunner::with_program("cargo");
    let gate = NativeSemanticsGate::new(&files, &runner);
    let selected = OsString::from("build with spaces");
    let local = files.root().join("../target").into_os_string();
    for (configured, expected) in [
        (Some(selected.clone()), selected),
        (None, local.clone()),
        (Some(OsString::new()), local),
    ] {
        let arguments = gate.oracle_arguments(configured);
        let directories = arguments
            .windows(2)
            .filter(|pair| pair[0] == "--target-dir")
            .map(|pair| &pair[1])
            .collect::<Vec<_>>();
        assert_eq!(directories, [&expected]);
    }
}
