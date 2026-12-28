//! Compiling the sources of a contract to a descriptor set.

use precision_contract_projection::{
    CompileError, DescriptorModel, SourceInfo, SourceSet, proto_files,
};

use crate::support::{
    FIXTURE_FILE, REGISTRY_FILE, contract_root, contract_sources, fixture_sources,
};

const MINIMAL_FIXTURE: &str = "syntax = \"proto3\";\npackage fixture.v1;\nmessage Empty {}\n";

#[test]
fn the_registry_options_of_the_repository_compile_with_their_imports() {
    let compiled = contract_sources()
        .compile(&[REGISTRY_FILE], SourceInfo::Drop)
        .unwrap();

    let model = DescriptorModel::from_bytes(compiled.bytes()).unwrap();

    assert!(model.pool().file_by_name(REGISTRY_FILE).is_some());
    assert!(
        model
            .pool()
            .file_by_name("google/protobuf/descriptor.proto")
            .is_some()
    );
}

#[test]
fn a_virtual_file_is_found_by_its_name() {
    let compiled = fixture_sources(MINIMAL_FIXTURE)
        .compile(&[FIXTURE_FILE], SourceInfo::Drop)
        .unwrap();

    let model = DescriptorModel::from_bytes(compiled.bytes()).unwrap();

    assert!(model.message("fixture.v1.Empty").is_some());
}

#[test]
fn a_virtual_file_takes_precedence_over_a_directory_file_of_the_same_name() {
    let replaced = "syntax = \"proto3\";\npackage precision.registry.v1;\nmessage Replaced {}\n";
    let compiled = contract_sources()
        .with_virtual_file(REGISTRY_FILE, replaced)
        .compile(&[REGISTRY_FILE], SourceInfo::Drop)
        .unwrap();

    let model = DescriptorModel::from_bytes(compiled.bytes()).unwrap();

    assert!(model.message("precision.registry.v1.Replaced").is_some());
    assert!(
        model
            .message("precision.registry.v1.OperationOptions")
            .is_none()
    );
}

#[test]
fn an_entry_file_no_source_holds_is_refused_by_name() {
    let refused = SourceSet::new().compile(&["missing/v1/missing.proto"], SourceInfo::Drop);

    assert!(matches!(
        refused,
        Err(CompileError::EntryFileNotFound { name }) if name == "missing/v1/missing.proto"
    ));
}

#[test]
fn a_source_that_does_not_parse_is_refused() {
    let refused =
        fixture_sources("this is not protobuf").compile(&[FIXTURE_FILE], SourceInfo::Drop);

    assert!(matches!(refused, Err(CompileError::Sources(_))));
}

#[test]
fn an_import_no_source_holds_is_refused() {
    let source =
        "syntax = \"proto3\";\npackage fixture.v1;\nimport \"nowhere/v1/nowhere.proto\";\n";

    let refused = fixture_sources(source).compile(&[FIXTURE_FILE], SourceInfo::Drop);

    assert!(matches!(refused, Err(CompileError::Sources(_))));
}

#[test]
fn compiling_twice_gives_the_same_bytes() {
    let first = fixture_sources(MINIMAL_FIXTURE)
        .compile(&[FIXTURE_FILE], SourceInfo::Keep)
        .unwrap();
    let second = fixture_sources(MINIMAL_FIXTURE)
        .compile(&[FIXTURE_FILE], SourceInfo::Keep)
        .unwrap();

    assert_eq!(first, second);
}

#[test]
fn dropping_the_source_information_changes_the_bytes_and_keeps_the_contract() {
    let kept = fixture_sources(
        "syntax = \"proto3\";\npackage fixture.v1;\n// Documented.\nmessage Empty {}\n",
    )
    .compile(&[FIXTURE_FILE], SourceInfo::Keep)
    .unwrap();

    let dropped = kept.without_source_info().unwrap();

    assert_ne!(kept.bytes(), dropped.bytes());
    let compiled_without = fixture_sources(
        "syntax = \"proto3\";\npackage fixture.v1;\n// Documented.\nmessage Empty {}\n",
    )
    .compile(&[FIXTURE_FILE], SourceInfo::Drop)
    .unwrap();
    assert_eq!(dropped, compiled_without);
}

#[test]
fn the_proto_files_of_the_repository_are_listed_sorted_by_their_name() {
    let root = contract_root();

    let files = proto_files(&root, &root.join("precision")).unwrap();

    assert_eq!(
        files,
        [
            "precision/abi/v1/abi.proto",
            "precision/analysis/v1/analysis.proto",
            "precision/analysis/v1/disassembly.proto",
            "precision/analysis/v1/native_analysis.proto",
            "precision/analysis/v1/static_report.proto",
            "precision/annotation/v1/annotation.proto",
            "precision/location/v1/location.proto",
            "precision/operation/v1/operation.proto",
            "precision/pagination/v1/pagination.proto",
            "precision/project/v1/project.proto",
            "precision/query/v1/query.proto",
            "precision/registry/v1/registry.proto",
            "precision/store/v1/store.proto",
            "precision/types/v1/types.proto",
        ]
    );

    let names: Vec<_> = files.iter().map(String::as_str).collect();
    let compiled = contract_sources()
        .compile(&names, SourceInfo::Drop)
        .unwrap();
    let model = DescriptorModel::from_bytes(compiled.bytes()).unwrap();
    for file in files {
        assert!(model.pool().file_by_name(&file).is_some(), "{file}");
    }
}

#[test]
fn a_directory_that_cannot_be_read_is_reported_with_its_path() {
    let root = contract_root();

    let refused = proto_files(&root, &root.join("missing"));

    assert!(
        matches!(refused, Err(CompileError::ListSources { path, .. }) if path.ends_with("missing"))
    );
}
