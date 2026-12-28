//! The merge driver registered in the repository: a merge git runs through it equals the merge in process.

mod records;

use std::fs;

use precision_binary_model::InputIdentity;
use precision_project_format::{EntityFile, FileMerge, ProjectManifest};
use precision_resource_bounds::ResourceBounds;

use crate::support::{BinaryProject, stderr, text_address};

fn comment(project: &BinaryProject, input: &str, author: &str, text: &str) {
    let address = text_address();
    project.succeed(&[
        "--author",
        author,
        "comment-address",
        "--element-input",
        input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        &address,
        "--text",
        text,
    ]);
}

#[test]
fn a_merge_through_the_registered_driver_equals_the_in_process_merge_of_the_same_inputs() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    comment(&project, &input, "alice", "the common comment");
    let path = project.entity_files().remove(0);
    let relative = path
        .strip_prefix(project.root())
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    let collaborator = project.clone_project();
    comment(
        &collaborator,
        &input,
        "bob",
        "a comment of the collaborator",
    );
    comment(&project, &input, "alice", "a comment of the owner");
    let collaborator_root = collaborator.root().to_string_lossy().into_owned();

    project.git(&["fetch", "--quiet", &collaborator_root, "HEAD"]);
    project.git(&["merge", "--no-edit", "FETCH_HEAD"]);

    let base = project.git(&["merge-base", "HEAD^1", "HEAD^2"]);
    let show = |revision: &str| {
        let output = std::process::Command::new("git")
            .args(["show", &format!("{revision}:{relative}")])
            .current_dir(project.root())
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
        output.stdout
    };
    let in_process = FileMerge::merge(
        &relative,
        &show(base.trim()),
        &show("HEAD^1"),
        &show("HEAD^2"),
        &ResourceBounds::default(),
    )
    .unwrap();
    assert!(!in_process.conflicted());
    assert_eq!(show("HEAD"), in_process.bytes());
    assert_eq!(fs::read(&path).unwrap(), in_process.bytes());
    let merged = String::from_utf8(in_process.bytes().to_vec()).unwrap();
    assert!(merged.contains("the common comment"), "{merged}");
    assert!(merged.contains("a comment of the collaborator"), "{merged}");
    assert!(merged.contains("a comment of the owner"), "{merged}");
}

#[test]
fn a_claim_one_side_deleted_and_the_other_retracted_fails_the_driver_and_equals_the_in_process_merge()
 {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    comment(&project, &input, "alice", "contested");
    let path = project.entity_files().remove(0);
    let relative = path
        .strip_prefix(project.root())
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    let base = fs::read(&path).unwrap();
    let theirs = String::from_utf8(base.clone())
        .unwrap()
        .replace("\"status\":\"active\"", "\"status\":\"retracted\"")
        .into_bytes();
    assert_ne!(base, theirs);
    let directory = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let file = directory.path().join(name);
        fs::write(&file, bytes).unwrap();
        file
    };
    let base_file = write("base", &base);
    let ours_file = write("ours", b"");
    let theirs_file = write("theirs", &theirs);

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_precision"))
        .arg("merge-driver")
        .arg(&base_file)
        .arg(&ours_file)
        .arg(&theirs_file)
        .arg(&relative)
        .output()
        .unwrap();

    let in_process =
        FileMerge::merge(&relative, &base, b"", &theirs, &ResourceBounds::default()).unwrap();
    assert!(in_process.conflicted());
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert_eq!(fs::read(&ours_file).unwrap(), in_process.bytes());
}

#[test]
fn merged_entity_output_refusal_preserves_ours_and_a_lifted_budget_publishes() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    comment(&project, &input, "alice", "ours");
    let path = project.entity_files().remove(0);
    let relative = path
        .strip_prefix(project.root())
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    let ours = fs::read(&path).unwrap();
    comment(&project, &input, "bob", "theirs");
    let complete = fs::read(&path).unwrap();
    let original = precision_project_format::EntityPath::parse(&relative).unwrap();
    let complete =
        EntityFile::parse(original.element(), &complete, &ResourceBounds::default()).unwrap();
    let ours_file =
        EntityFile::parse(original.element(), &ours, &ResourceBounds::default()).unwrap();
    let theirs = EntityFile::builder()
        .element(original.element())
        .claims(
            complete
                .claims()
                .iter()
                .filter(|claim| ours_file.get(&claim.id()).is_none())
                .cloned(),
        )
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let expected = complete.to_bytes().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let base_path = directory.path().join("base");
    let ours_path = directory.path().join("ours");
    let theirs_path = directory.path().join("theirs");
    fs::write(&base_path, b"").unwrap();
    fs::write(&ours_path, &ours).unwrap();
    fs::write(&theirs_path, &theirs).unwrap();
    let invoke = |count: &str| {
        project.run(&[
            "--project-record-count",
            count,
            "merge-driver",
            &base_path.to_string_lossy(),
            &ours_path.to_string_lossy(),
            &theirs_path.to_string_lossy(),
            &relative,
        ])
    };
    let refused = invoke("1");
    assert!(!refused.status.success(), "{}", stderr(&refused));
    assert!(
        stderr(&refused).contains("project-record-count"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(fs::read(&ours_path).unwrap(), ours);
    let admitted = invoke("2");
    assert!(admitted.status.success(), "{}", stderr(&admitted));
    assert_eq!(fs::read(&ours_path).unwrap(), expected);
    let bounds = ResourceBounds::builder().project_record_count(2).build();
    assert_eq!(
        EntityFile::parse(original.element(), &expected, &bounds).unwrap(),
        complete
    );
}

#[test]
fn merged_manifest_output_refusal_preserves_ours_and_exact_budget_publishes() {
    let project = BinaryProject::new();
    let ours_input = InputIdentity::of_content(b"ours");
    let theirs_input = InputIdentity::of_content(b"theirs");
    let ours = ProjectManifest::builder()
        .inputs(vec![ours_input])
        .build()
        .to_bytes()
        .unwrap();
    let theirs = ProjectManifest::builder()
        .inputs(vec![theirs_input])
        .build()
        .to_bytes()
        .unwrap();
    let expected = ProjectManifest::builder()
        .inputs(vec![ours_input, theirs_input])
        .build();
    let expected_bytes = expected.to_bytes().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let base_path = directory.path().join("base");
    let ours_path = directory.path().join("ours");
    let theirs_path = directory.path().join("theirs");
    fs::write(&base_path, b"").unwrap();
    fs::write(&ours_path, &ours).unwrap();
    fs::write(&theirs_path, &theirs).unwrap();
    let invoke = |limit: usize| {
        project.run(&[
            "--project-file-size",
            &limit.to_string(),
            "merge-driver",
            &base_path.to_string_lossy(),
            &ours_path.to_string_lossy(),
            &theirs_path.to_string_lossy(),
            "precision/project.json",
        ])
    };
    let refused = invoke(expected_bytes.len() - 1);
    assert!(!refused.status.success(), "{}", stderr(&refused));
    assert!(
        stderr(&refused).contains("project-file-size"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(fs::read(&ours_path).unwrap(), ours);
    let admitted = invoke(expected_bytes.len());
    assert!(admitted.status.success(), "{}", stderr(&admitted));
    assert_eq!(fs::read(&ours_path).unwrap(), expected_bytes);
    let bounds = ResourceBounds::builder()
        .project_file_size_bytes(expected_bytes.len() as u64)
        .build();
    assert_eq!(
        ProjectManifest::parse(&expected_bytes, &bounds).unwrap(),
        expected
    );
}

/// Exit status of a merge driver that refused its input: git reads a status above 128 as a failed merge.
const DRIVER_FAILURE_EXIT: i32 = 129;

/// Exit status of a merge driver that left a conflict: git reads it as an unresolved merge.
const DRIVER_CONFLICT_EXIT: i32 = 1;

fn relative_path(project: &BinaryProject, path: &std::path::Path) -> String {
    path.strip_prefix(project.root())
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}

fn git_output(root: &std::path::Path, arguments: &[&str]) -> std::process::Output {
    std::process::Command::new("git")
        .args(arguments)
        .current_dir(root)
        .output()
        .unwrap()
}

#[test]
fn a_refused_version_exits_with_the_driver_failure_status_and_names_the_step_and_the_file() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    comment(&project, &input, "alice", "the common comment");
    let path = project.entity_files().remove(0);
    let relative = relative_path(&project, &path);
    let base = fs::read(&path).unwrap();
    let theirs = b"not a project file\n";
    let directory = tempfile::tempdir().unwrap();
    let base_file = directory.path().join("base");
    let ours_file = directory.path().join("ours");
    let theirs_file = directory.path().join("theirs");
    fs::write(&base_file, &base).unwrap();
    fs::write(&ours_file, &base).unwrap();
    fs::write(&theirs_file, theirs).unwrap();

    let output = project.run(&[
        "merge-driver",
        &base_file.to_string_lossy(),
        &ours_file.to_string_lossy(),
        &theirs_file.to_string_lossy(),
        &relative,
    ]);

    assert_eq!(
        output.status.code(),
        Some(DRIVER_FAILURE_EXIT),
        "{}",
        stderr(&output)
    );
    let report = stderr(&output);
    assert!(
        report.contains(&format!("refused {relative} at the their version step")),
        "{report}"
    );
    assert!(report.contains("caused by:"), "{report}");
    assert_eq!(fs::read(&ours_file).unwrap(), base);
}

#[test]
fn a_conflict_keeps_the_conflict_status_and_is_not_reported_as_a_refusal() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    comment(&project, &input, "alice", "contested");
    let path = project.entity_files().remove(0);
    let relative = relative_path(&project, &path);
    let base = fs::read(&path).unwrap();
    let theirs = String::from_utf8(base.clone())
        .unwrap()
        .replace("\"status\":\"active\"", "\"status\":\"retracted\"")
        .into_bytes();
    let directory = tempfile::tempdir().unwrap();
    let base_file = directory.path().join("base");
    let ours_file = directory.path().join("ours");
    let theirs_file = directory.path().join("theirs");
    fs::write(&base_file, &base).unwrap();
    fs::write(&ours_file, b"").unwrap();
    fs::write(&theirs_file, &theirs).unwrap();

    let output = project.run(&[
        "merge-driver",
        &base_file.to_string_lossy(),
        &ours_file.to_string_lossy(),
        &theirs_file.to_string_lossy(),
        &relative,
    ]);

    assert_eq!(
        output.status.code(),
        Some(DRIVER_CONFLICT_EXIT),
        "{}",
        stderr(&output)
    );
    assert!(!stderr(&output).contains("refused"), "{}", stderr(&output));
}

#[test]
fn a_git_merge_refused_by_the_driver_is_a_failed_merge_and_leaves_no_conflict_stage() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    comment(&project, &input, "alice", "the common comment");
    let path = project.entity_files().remove(0);
    let relative = relative_path(&project, &path);
    let collaborator = project.clone_project();
    fs::write(collaborator.root().join(&relative), b"not a project file\n").unwrap();
    collaborator.git(&["commit", "--quiet", "-am", "a version the driver refuses"]);
    comment(&project, &input, "alice", "a comment of the owner");
    let ours_before = fs::read(&path).unwrap();
    let collaborator_root = collaborator.root().to_string_lossy().into_owned();
    project.git(&["fetch", "--quiet", &collaborator_root, "HEAD"]);

    let merge = git_output(project.root(), &["merge", "--no-edit", "FETCH_HEAD"]);

    assert!(!merge.status.success(), "{}", stderr(&merge));
    let report = stderr(&merge);
    assert!(report.contains("the merge driver refused"), "{report}");
    assert!(report.contains(&relative), "{report}");
    assert!(
        report.contains("failed to execute internal merge"),
        "git reports the driver status as a failure: {report}"
    );
    assert!(!report.contains("CONFLICT"), "{report}");
    let unmerged = git_output(project.root(), &["ls-files", "-u", "--", &relative]);
    assert!(unmerged.stdout.is_empty(), "{}", stderr(&unmerged));
    assert!(!project.root().join(".git").join("MERGE_HEAD").exists());
    assert_eq!(fs::read(&path).unwrap(), ours_before);
}

#[test]
fn a_git_merge_with_a_claim_conflict_stays_a_conflict_with_stages_one_to_three() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    comment(&project, &input, "alice", "contested");
    let path = project.entity_files().remove(0);
    let relative = relative_path(&project, &path);
    let collaborator = project.clone_project();
    let theirs = fs::read_to_string(collaborator.root().join(&relative))
        .unwrap()
        .replace("\"status\":\"active\"", "\"status\":\"retracted\"");
    fs::write(collaborator.root().join(&relative), theirs).unwrap();
    collaborator.git(&[
        "commit",
        "--quiet",
        "-am",
        "a retraction of the collaborator",
    ]);
    fs::write(&path, b"").unwrap();
    project.git(&["commit", "--quiet", "-am", "an emptied file of the owner"]);
    let collaborator_root = collaborator.root().to_string_lossy().into_owned();
    project.git(&["fetch", "--quiet", &collaborator_root, "HEAD"]);

    let merge = git_output(project.root(), &["merge", "--no-edit", "FETCH_HEAD"]);

    assert!(!merge.status.success(), "{}", stderr(&merge));
    let report = stderr(&merge);
    assert!(!report.contains("the merge driver refused"), "{report}");
    assert!(
        !report.contains("failed to execute internal merge"),
        "{report}"
    );
    let unmerged = git_output(project.root(), &["ls-files", "-u", "--", &relative]);
    let stages = String::from_utf8(unmerged.stdout).unwrap();
    for stage in ["1", "2", "3"] {
        assert!(
            stages
                .lines()
                .any(|line| line.ends_with(&format!("\t{relative}"))
                    && line.contains(&format!(" {stage}\t"))),
            "stage {stage} missing from {stages}"
        );
    }
    assert!(project.root().join(".git").join("MERGE_HEAD").exists());
}
