//! Package dependencies are acyclic even when several source files share one package.

use precision_contract_projection::{
    DescriptorModel, GuardrailChecker, GuardrailViolation, SourceInfo, proto_files,
};

use crate::support::{REGISTRY_FILE, contract_root, contract_sources};

fn graph_model(files: &[(&str, &str)], entries: &[&str]) -> DescriptorModel {
    let mut sources = contract_sources();
    for (name, source) in files {
        sources = sources.with_virtual_file(name, source);
    }
    let mut entries = entries.to_vec();
    entries.push(REGISTRY_FILE);
    let compiled = sources.compile(&entries, SourceInfo::Drop).unwrap();
    DescriptorModel::from_bytes(compiled.bytes()).unwrap()
}

fn cycles(model: &DescriptorModel) -> Vec<GuardrailViolation> {
    let report = GuardrailChecker::check(model).unwrap();
    report.violations().to_vec()
}

#[test]
fn an_acyclic_file_graph_cannot_hide_a_package_cycle() {
    let model = graph_model(
        &[
            (
                "alpha/root.proto",
                "syntax = \"proto3\"; package alpha; import \"beta/leaf.proto\"; message Root {}",
            ),
            (
                "alpha/leaf.proto",
                "syntax = \"proto3\"; package alpha; message Leaf {}",
            ),
            (
                "beta/root.proto",
                "syntax = \"proto3\"; package beta; import \"alpha/leaf.proto\"; message Root {}",
            ),
            (
                "beta/leaf.proto",
                "syntax = \"proto3\"; package beta; message Leaf {}",
            ),
        ],
        &["alpha/root.proto", "beta/root.proto"],
    );
    let report = GuardrailChecker::check(&model).unwrap();

    assert_eq!(
        report.violations(),
        [GuardrailViolation::PackageImportCycle {
            packages: vec!["alpha".to_owned(), "beta".to_owned()],
        }]
    );
}

#[test]
fn imports_inside_one_package_do_not_create_a_cycle() {
    let model = graph_model(
        &[
            (
                "alpha/root.proto",
                "syntax = \"proto3\"; package alpha; import \"alpha/leaf.proto\"; message Root {}",
            ),
            (
                "alpha/leaf.proto",
                "syntax = \"proto3\"; package alpha; message Leaf {}",
            ),
        ],
        &["alpha/root.proto"],
    );
    assert_eq!(cycles(&model), Vec::<GuardrailViolation>::new());
}

#[test]
fn an_imported_only_package_participates_in_a_three_package_cycle() {
    let model = graph_model(
        &[
            (
                "alpha/root.proto",
                "syntax = \"proto3\"; package alpha; import \"beta/root.proto\"; message Root {}",
            ),
            (
                "beta/root.proto",
                "syntax = \"proto3\"; package beta; import \"gamma/root.proto\"; message Root {}",
            ),
            (
                "gamma/root.proto",
                "syntax = \"proto3\"; package gamma; import \"alpha/leaf.proto\"; message Root {}",
            ),
            (
                "alpha/leaf.proto",
                "syntax = \"proto3\"; package alpha; message Leaf {}",
            ),
        ],
        &["alpha/root.proto"],
    );
    assert_eq!(
        cycles(&model),
        [GuardrailViolation::PackageImportCycle {
            packages: vec!["alpha".to_owned(), "beta".to_owned(), "gamma".to_owned()],
        }]
    );
}

#[test]
fn independent_cycles_are_all_reported_in_stable_order() {
    let mut files = vec![
        (
            "a/root.proto",
            "syntax = \"proto3\"; package a; import \"b/root.proto\"; message Root {}",
        ),
        (
            "b/root.proto",
            "syntax = \"proto3\"; package b; import \"a/leaf.proto\"; message Root {}",
        ),
        (
            "a/leaf.proto",
            "syntax = \"proto3\"; package a; message Leaf {}",
        ),
        (
            "c/root.proto",
            "syntax = \"proto3\"; package c; import \"d/root.proto\"; message Root {}",
        ),
        (
            "d/root.proto",
            "syntax = \"proto3\"; package d; import \"c/leaf.proto\"; message Root {}",
        ),
        (
            "c/leaf.proto",
            "syntax = \"proto3\"; package c; message Leaf {}",
        ),
    ];
    let expected = [
        GuardrailViolation::PackageImportCycle {
            packages: vec!["a".to_owned(), "b".to_owned()],
        },
        GuardrailViolation::PackageImportCycle {
            packages: vec!["c".to_owned(), "d".to_owned()],
        },
    ];
    assert_eq!(
        cycles(&graph_model(&files, &["c/root.proto", "a/root.proto"])),
        expected
    );
    files.reverse();
    assert_eq!(
        cycles(&graph_model(&files, &["a/root.proto", "c/root.proto"])),
        expected
    );
}

#[test]
fn a_diamond_of_package_imports_is_acyclic() {
    let model = graph_model(
        &[
            (
                "root.proto",
                "syntax = \"proto3\"; package root; import \"left.proto\"; import \"right.proto\"; message Root {}",
            ),
            (
                "left.proto",
                "syntax = \"proto3\"; package left; import \"leaf.proto\"; message Left {}",
            ),
            (
                "right.proto",
                "syntax = \"proto3\"; package right; import \"leaf.proto\"; message Right {}",
            ),
            (
                "leaf.proto",
                "syntax = \"proto3\"; package leaf; message Leaf {}",
            ),
        ],
        &["root.proto"],
    );
    assert_eq!(cycles(&model), Vec::<GuardrailViolation>::new());
}

#[test]
fn the_contract_sources_have_no_package_import_cycle() {
    let root = contract_root();
    let files = proto_files(&root, &root.join("precision")).unwrap();
    let entries: Vec<_> = files.iter().map(String::as_str).collect();
    let compiled = contract_sources()
        .compile(&entries, SourceInfo::Drop)
        .unwrap();
    let model = DescriptorModel::from_bytes(compiled.bytes()).unwrap();
    assert_eq!(cycles(&model), Vec::<GuardrailViolation>::new());
}
