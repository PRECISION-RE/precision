//! Reading the project tree from disk: what imports and what is refused by name.

use std::fs;
use std::path::Path;

use precision_binary_model::InputIdentity;
use precision_project_format::{
    EntityFile, EntityFileError, EntityPathError, ProjectFile, ProjectManifest, ReadError,
    RejectedFile, RejectionReason, TreeError, TreeReader, remove_file, remove_leftovers,
    replace_file,
};
use precision_resource_bounds::{ResourceBound, ResourceBounds};

use crate::common::{element, element_of, entity_with, input, path_of};

fn bounds() -> ResourceBounds {
    ResourceBounds::default()
}

fn manifest() -> ProjectManifest {
    ProjectManifest::builder()
        .inputs(vec![InputIdentity::of_content(b"the image")])
        .build()
}

fn write_manifest(root: &Path) {
    replace_file(
        &root.join(ProjectFile::manifest_path()),
        &manifest().to_bytes().unwrap(),
    )
    .unwrap();
}

fn write_entity(root: &Path, address: u64, count: usize) -> EntityFile {
    let file = entity_with(address, count);
    replace_file(&root.join(path_of(address)), &file.to_bytes().unwrap()).unwrap();
    file
}

fn project() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    write_manifest(root.path());
    root
}

fn type_entity(identity_byte: u8, count: usize) -> EntityFile {
    use precision_claims::{Claim, ClaimContent, Element};
    let subject = Element::Type {
        type_id: precision_types::TypeId::from_digest([identity_byte; 32]),
    };
    let template = entity_with(0x1000, count);
    let claims = template.claims().iter().map(|claim| {
        let content = claim.content();
        Claim::new(
            ClaimContent::builder()
                .bounds(&precision_resource_bounds::ResourceBounds::default())
                .element(subject)
                .value(content.value().clone())
                .source(content.source())
                .producer(content.producer().clone())
                .attribution(content.attribution().clone())
                .evidence(content.evidence())
                .build()
                .unwrap(),
        )
    });
    EntityFile::builder()
        .element(subject)
        .claims(claims)
        .build()
        .unwrap()
}

#[test]
fn types_and_addresses_import_together_while_malformed_type_paths_are_reported() {
    let root = project();
    let address = write_entity(root.path(), 0x1000, 1);
    let definition = type_entity(0xab, 1);
    replace_file(
        &root.path().join(definition.path().relative_path()),
        &definition.to_bytes().unwrap(),
    )
    .unwrap();
    for name in ["invalid.jsonl", "invalid.json", "nested/child.jsonl"] {
        replace_file(&root.path().join("precision/types").join(name), b"\n").unwrap();
    }
    let import = TreeReader::new(&bounds()).read(root.path()).unwrap();
    assert_eq!(import.entities().len(), 2);
    assert_eq!(import.entities().get(&address.element()), Some(&address));
    assert_eq!(
        import.entities().get(&definition.element()),
        Some(&definition)
    );
    let reasons: Vec<_> = import.rejected().iter().map(RejectedFile::reason).collect();
    assert!(matches!(
        reasons.as_slice(),
        [
            RejectionReason::Path(EntityPathError::TypeFileExtension { .. }),
            RejectionReason::Path(EntityPathError::TypeIdentity { .. }),
            RejectionReason::Path(EntityPathError::NotAnEntityPath { .. }),
        ]
    ));
}

#[test]
fn type_files_obey_the_same_read_bound_and_import_independently() {
    let root = project();
    let small_type = type_entity(0xab, 1);
    let large_type = type_entity(0xcd, 60);
    for definition in [&small_type, &large_type] {
        replace_file(
            &root.path().join(definition.path().relative_path()),
            &definition.to_bytes().unwrap(),
        )
        .unwrap();
    }
    let small = ResourceBounds::builder()
        .project_file_size_bytes(8 * 1024)
        .build();
    let import = TreeReader::new(&small).read(root.path()).unwrap();
    assert_eq!(import.entities().len(), 1);
    assert_eq!(
        import.entities().get(&small_type.element()),
        Some(&small_type)
    );
    let [rejected] = import.rejected() else {
        panic!("one oversized type file expected")
    };
    assert_eq!(rejected.path(), large_type.path().relative_path());
    assert!(matches!(
        rejected.reason(),
        RejectionReason::Read(ReadError::Bound(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectFileSize,
                ..
            }
        ))
    ));
}

#[test]
fn an_entity_group_that_is_a_file_is_reported_without_losing_the_other_group() {
    let root = project();
    let address = write_entity(root.path(), 0x1000, 1);
    fs::write(root.path().join("precision/types"), b"not a directory").unwrap();
    let import = TreeReader::new(&bounds()).read(root.path()).unwrap();
    assert_eq!(import.entities().get(&address.element()), Some(&address));
    let [rejected] = import.rejected() else {
        panic!("one invalid entity group expected")
    };
    assert_eq!(rejected.path(), "precision/types");
    assert!(matches!(
        rejected.reason(),
        RejectionReason::NotARegularFile
    ));
}

#[test]
fn a_written_tree_reads_back_whole() {
    let root = project();
    let first = write_entity(root.path(), 0x1000, 3);
    let second = write_entity(root.path(), 0x0040_2000, 2);

    let import = TreeReader::new(&bounds()).read(root.path()).unwrap();

    assert_eq!(import.manifest(), &manifest());
    assert_eq!(import.entities().len(), 2);
    assert_eq!(import.entities().get(&element(0x1000)), Some(&first));
    assert_eq!(import.entities().get(&element(0x0040_2000)), Some(&second));
    assert!(import.rejected().is_empty());
}

#[test]
fn a_project_without_entities_reads_as_empty() {
    let root = project();
    let import = TreeReader::new(&bounds()).read(root.path()).unwrap();
    assert!(import.entities().is_empty());
    assert!(import.rejected().is_empty());
}

#[test]
fn a_hand_edited_file_is_refused_by_name_while_the_other_files_import() {
    let root = project();
    write_entity(root.path(), 0x1000, 2);
    write_entity(root.path(), 0x2000, 2);
    let edited = root.path().join(path_of(0x3000));
    let good = entity_with(0x3000, 2).to_bytes().unwrap();
    replace_file(&edited, &good).unwrap();
    let mut text = String::from_utf8(good).unwrap();
    text = text.replacen("name_", "NAME_", 1);
    fs::write(&edited, text).unwrap();

    let import = TreeReader::new(&bounds()).read(root.path()).unwrap();

    assert_eq!(import.entities().len(), 2);
    assert!(import.entities().contains_key(&element(0x1000)));
    assert!(import.entities().contains_key(&element(0x2000)));
    let [rejected] = import.rejected() else {
        panic!("exactly one rejected file expected");
    };
    assert_eq!(rejected.path(), path_of(0x3000));
    assert!(matches!(
        rejected.reason(),
        RejectionReason::Content(EntityFileError::Record { line: 1, .. })
    ));
}

#[test]
fn each_kind_of_damage_is_refused_with_its_own_typed_reason() {
    let root = project();
    let damage: [(u64, Vec<u8>); 4] = [
        (0x1000, b"".to_vec()),
        (0x2000, b"{\"truncated\":".to_vec()),
        (0x3000, b"\n".to_vec()),
        (0x4000, entity_with(0x9000, 1).to_bytes().unwrap()),
    ];
    for (address, bytes) in &damage {
        let path = root.path().join(path_of(*address));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    let import = TreeReader::new(&bounds()).read(root.path()).unwrap();

    assert!(import.entities().is_empty());
    let reasons: Vec<(&str, &RejectionReason)> = import
        .rejected()
        .iter()
        .map(|rejected| (rejected.path(), rejected.reason()))
        .collect();
    assert_eq!(reasons.len(), 4);
    assert!(matches!(
        reasons[0].1,
        RejectionReason::Content(EntityFileError::Empty)
    ));
    assert!(matches!(
        reasons[1].1,
        RejectionReason::Content(EntityFileError::MissingFinalNewline)
    ));
    assert!(matches!(
        reasons[2].1,
        RejectionReason::Content(EntityFileError::BlankLine { line: 1 })
    ));
    assert!(matches!(
        reasons[3].1,
        RejectionReason::Content(EntityFileError::ForeignElement { line: 1, .. })
    ));
    let paths: Vec<&str> = reasons.iter().map(|(path, _)| *path).collect();
    let mut sorted = paths.clone();
    sorted.sort_unstable();
    assert_eq!(paths, sorted, "rejected files are listed by path");
}

#[test]
fn a_file_that_is_not_an_entity_file_is_refused_by_name() {
    let root = project();
    write_entity(root.path(), 0x1000, 1);
    let entities = root.path().join("precision").join("entities");
    let input_directory = entities.join(input().to_string());
    fs::write(entities.join("notes.txt"), "scratch").unwrap();
    fs::create_dir_all(input_directory.join("runtime_image").join("loose")).unwrap();
    fs::write(
        input_directory
            .join("runtime_image")
            .join("loose")
            .join("1000.jsonl"),
        "{}\n",
    )
    .unwrap();
    fs::write(
        input_directory
            .join("runtime_image")
            .join("000000000000")
            .join("zzzz.jsonl"),
        "{}\n",
    )
    .unwrap();
    let stranger = entities.join("not-an-input").join("runtime_image");
    fs::create_dir_all(stranger.join("000000000000")).unwrap();
    fs::write(stranger.join("000000000000").join("1000.jsonl"), "{}\n").unwrap();

    let import = TreeReader::new(&bounds()).read(root.path()).unwrap();

    assert_eq!(import.entities().len(), 1);
    let paths: Vec<&str> = import.rejected().iter().map(RejectedFile::path).collect();
    let in_input = |rest: &str| format!("precision/entities/{}/{rest}", input());
    let mut expected = [
        "precision/entities/not-an-input/runtime_image/000000000000/1000.jsonl".to_owned(),
        "precision/entities/notes.txt".to_owned(),
        in_input("runtime_image/000000000000/zzzz.jsonl"),
        in_input("runtime_image/loose/1000.jsonl"),
    ];
    expected.sort_unstable();
    assert_eq!(paths, expected);
    let reason_of = |path: &str| {
        import
            .rejected()
            .iter()
            .find(|rejected| rejected.path() == path)
            .map(RejectedFile::reason)
            .expect("the file is listed")
    };
    assert!(matches!(
        reason_of("precision/entities/not-an-input/runtime_image/000000000000/1000.jsonl"),
        RejectionReason::Path(EntityPathError::MalformedInput { .. })
    ));
    assert!(matches!(
        reason_of(&in_input("runtime_image/000000000000/zzzz.jsonl")),
        RejectionReason::Path(EntityPathError::MalformedFileName { .. })
    ));
    assert!(matches!(
        reason_of(&in_input("runtime_image/loose/1000.jsonl")),
        RejectionReason::Path(EntityPathError::MalformedShard { .. })
    ));
}

#[test]
fn the_same_address_of_two_inputs_reads_back_as_two_entities() {
    let root = project();
    let other = InputIdentity::of_content(b"another build");
    let mut written = Vec::new();
    for identity in [input(), other] {
        let file = EntityFile::builder()
            .element(element_of(identity, 0x1000))
            .claims([crate::common::name_claim_on(
                identity,
                0x1000,
                "main",
                precision_claims::SourceClass::DebugInformation,
                "author",
            )])
            .build()
            .unwrap();
        replace_file(
            &root.path().join(file.path().relative_path()),
            &file.to_bytes().unwrap(),
        )
        .unwrap();
        written.push(file);
    }

    let import = TreeReader::new(&bounds()).read(root.path()).unwrap();

    assert_eq!(import.entities().len(), 2);
    for file in &written {
        assert_eq!(import.entities().get(&file.element()), Some(file));
    }
    assert!(import.rejected().is_empty());
}

#[test]
fn a_file_over_the_size_bound_is_refused_naming_the_bound_while_the_others_import() {
    let root = project();
    write_entity(root.path(), 0x1000, 1);
    write_entity(root.path(), 0x2000, 60);
    let small = ResourceBounds::builder()
        .project_file_size_bytes(8 * 1024)
        .build();

    let import = TreeReader::new(&small).read(root.path()).unwrap();

    assert_eq!(import.entities().len(), 1);
    let [rejected] = import.rejected() else {
        panic!("exactly one rejected file expected");
    };
    assert_eq!(rejected.path(), path_of(0x2000));
    assert!(matches!(
        rejected.reason(),
        RejectionReason::Read(ReadError::Bound(
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectFileSize,
                ..
            }
        ))
    ));
}

#[test]
fn a_project_without_a_manifest_is_refused_naming_the_path() {
    let root = tempfile::tempdir().unwrap();
    let error = TreeReader::new(&bounds()).read(root.path()).unwrap_err();
    let TreeError::MissingManifest { path } = error else {
        panic!("a missing manifest expected");
    };
    assert!(path.ends_with("project.json"));
}

#[test]
fn a_malformed_manifest_is_refused_naming_the_path() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(ProjectFile::manifest_path());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "{\"format\":\"99.0.0\"}\n").unwrap();

    let error = TreeReader::new(&bounds()).read(root.path()).unwrap_err();

    let TreeError::Manifest { path: named, .. } = error else {
        panic!("a refused manifest expected");
    };
    assert_eq!(named, path);
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_is_not_followed() {
    let root = project();
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("elsewhere.jsonl");
    fs::write(&target, entity_with(0x1000, 1).to_bytes().unwrap()).unwrap();
    let link = root.path().join(path_of(0x1000));
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();

    let import = TreeReader::new(&bounds()).read(root.path()).unwrap();

    assert!(import.entities().is_empty());
    assert!(matches!(
        import.rejected()[0].reason(),
        RejectionReason::NotARegularFile
    ));
}

#[test]
fn replacing_a_file_leaves_the_new_content_and_no_temporary_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("deep").join("er").join("file.jsonl");
    replace_file(&path, b"old").unwrap();
    replace_file(&path, b"new content").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new content");
    let names: Vec<String> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["file.jsonl"]);
}

#[test]
fn leftover_temporary_files_are_cleared_and_other_files_are_left() {
    let directory = tempfile::tempdir().unwrap();
    let nested = directory.path().join("a").join("b");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join(".precision-abc123.tmp"), "partial").unwrap();
    fs::write(directory.path().join(".precision-top.tmp"), "partial").unwrap();
    fs::write(nested.join("kept.jsonl"), "kept").unwrap();
    fs::write(nested.join(".precision-other"), "kept").unwrap();

    assert_eq!(remove_leftovers(directory.path()).unwrap(), 2);

    assert!(nested.join("kept.jsonl").exists());
    assert!(nested.join(".precision-other").exists());
    assert!(!nested.join(".precision-abc123.tmp").exists());
    assert_eq!(
        remove_leftovers(&directory.path().join("absent")).unwrap(),
        0
    );
}

#[test]
fn removing_a_file_that_does_not_exist_succeeds() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("file.jsonl");
    fs::write(&path, "x").unwrap();
    remove_file(&path).unwrap();
    remove_file(&path).unwrap();
    assert!(!path.exists());
}

#[test]
fn conflict_reviews_import_with_types_addresses_and_missing_original_claim_files() {
    use precision_attribution::TrackingLevel;
    use precision_project_format::ConflictFile;
    let root = project();
    let address = write_entity(root.path(), 0x1000, 1);
    let definition = type_entity(0xab, 1);
    replace_file(
        &root.path().join(definition.path().relative_path()),
        &definition.to_bytes().unwrap(),
    )
    .unwrap();
    let review = crate::common::conflict_review(0x2000, "alice", TrackingLevel::Complete);
    let file = ConflictFile::new(review.conflict().id(), [review.clone()]).unwrap();
    replace_file(
        &root.path().join(file.path().relative_path()),
        &file.to_bytes().unwrap(),
    )
    .unwrap();
    let imported = TreeReader::new(&bounds()).read(root.path()).unwrap();
    assert_eq!(imported.entities().len(), 2);
    assert_eq!(imported.entities().get(&address.element()), Some(&address));
    assert_eq!(imported.conflicts().get(&file.conflict()), Some(&file));
    assert_eq!(
        imported.conflicts()[&file.conflict()].acknowledgements()[0].claims(),
        review.claims()
    );
    assert_eq!(imported.rejected().len(), 0);
}

#[test]
fn damaged_review_paths_and_content_are_reported_while_valid_files_import() {
    use precision_attribution::TrackingLevel;
    use precision_project_format::{
        ConflictFile, ConflictFileError, ConflictPathError, RecordFileError,
    };
    let root = project();
    write_entity(root.path(), 0x1000, 1);
    let review = crate::common::conflict_review(0x2000, "alice", TrackingLevel::Complete);
    let file = ConflictFile::new(review.conflict().id(), [review]).unwrap();
    replace_file(
        &root.path().join(file.path().relative_path()),
        &file.to_bytes().unwrap(),
    )
    .unwrap();
    for (name, bytes) in [
        ("invalid.json", b"\n".as_slice()),
        ("invalid.jsonl", b"\n"),
        ("nested/child.jsonl", b"\n"),
    ] {
        replace_file(&root.path().join("precision/conflicts").join(name), bytes).unwrap();
    }
    let damaged = crate::common::conflict_review(0x3000, "alice", TrackingLevel::Complete);
    let damaged = ConflictFile::new(damaged.conflict().id(), [damaged]).unwrap();
    replace_file(&root.path().join(damaged.path().relative_path()), b"\n").unwrap();
    let imported = TreeReader::new(&bounds()).read(root.path()).unwrap();
    assert_eq!(imported.entities().len(), 1);
    assert_eq!(imported.conflicts().get(&file.conflict()), Some(&file));
    assert_eq!(imported.rejected().len(), 4);
    assert!(imported.rejected().iter().any(|file| matches!(
        file.reason(),
        RejectionReason::ConflictPath(ConflictPathError::FileExtension { .. })
    )));
    assert!(imported.rejected().iter().any(|file| matches!(
        file.reason(),
        RejectionReason::ConflictPath(ConflictPathError::Identifier { .. })
    )));
    assert!(imported.rejected().iter().any(|file| matches!(
        file.reason(),
        RejectionReason::ConflictPath(ConflictPathError::NotAConflictPath { .. })
    )));
    assert!(imported.rejected().iter().any(|file| matches!(
        file.reason(),
        RejectionReason::ConflictContent(ConflictFileError::File(RecordFileError::BlankLine {
            line: 1
        }))
    )));
}

#[test]
fn review_tree_reads_respect_file_budgets_and_explicit_directory_failures() {
    use precision_attribution::TrackingLevel;
    use precision_project_format::ConflictFile;
    let root = project();
    let empty = TreeReader::new(&bounds()).read(root.path()).unwrap();
    assert_eq!(empty.conflicts().len(), 0);
    let review = crate::common::conflict_review(0x2000, "alice", TrackingLevel::Complete);
    let file = ConflictFile::new(review.conflict().id(), [review]).unwrap();
    let bytes = file.to_bytes().unwrap();
    replace_file(&root.path().join(file.path().relative_path()), &bytes).unwrap();
    let small = ResourceBounds::builder()
        .project_file_size_bytes(bytes.len() as u64 - 1)
        .build();
    let imported = TreeReader::new(&small).read(root.path()).unwrap();
    assert_eq!(imported.conflicts().len(), 0);
    assert!(matches!(
        imported.rejected()[0].reason(),
        RejectionReason::Read(ReadError::Bound(_))
    ));
    let other = project();
    replace_file(
        &other.path().join("precision/conflicts"),
        b"not a directory",
    )
    .unwrap();
    let imported = TreeReader::new(&bounds()).read(other.path()).unwrap();
    assert!(matches!(
        imported.rejected()[0].reason(),
        RejectionReason::NotARegularFile
    ));
}
