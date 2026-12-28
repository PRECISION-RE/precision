use std::fs;

use precision_project_format::{EntityFile, EntityPath, FileMerge};
use precision_resource_bounds::ResourceBounds;

use super::{comment, git_output, relative_path};
use crate::support::{BinaryProject, stderr};

fn assert_record(project: &BinaryProject, relative: &str) -> Vec<u8> {
    let output = git_output(project.root(), &["show", &format!("HEAD:{relative}")]);
    assert!(output.status.success(), "{}", stderr(&output));
    let element = EntityPath::parse(relative).unwrap().element();
    let entity = EntityFile::parse(element, &output.stdout, &ResourceBounds::default()).unwrap();
    assert_eq!(
        entity.records().len(),
        1,
        "committed conflict evidence survives git add and commit"
    );
    assert_eq!(entity.claims().len(), 1);
    output.stdout
}

#[test]
fn committed_merge_evidence_survives_add_commit_and_cherry_pick() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    comment(&project, &input, "alice", "contested");
    let path = project.entity_files().remove(0);
    let relative = relative_path(&project, &path);
    let base = project.git(&["rev-parse", "HEAD"]);
    let base_bytes = fs::read(&path).unwrap();
    let theirs = String::from_utf8(base_bytes.clone())
        .unwrap()
        .replace("\"status\":\"active\"", "\"status\":\"retracted\"");
    let collaborator = project.clone_project();
    fs::write(collaborator.root().join(&relative), &theirs).unwrap();
    collaborator.git(&["commit", "--quiet", "-am", "retract contested claim"]);
    fs::write(&path, b"").unwrap();
    project.git(&["commit", "--quiet", "-am", "delete contested claim"]);
    let deletion = project.git(&["rev-parse", "HEAD"]);
    project.git(&[
        "fetch",
        "--quiet",
        &collaborator.root().to_string_lossy(),
        "HEAD",
    ]);
    let merge = git_output(project.root(), &["merge", "--no-edit", "FETCH_HEAD"]);
    assert!(!merge.status.success(), "a new semantic conflict stops git");
    let expected = FileMerge::merge(
        &relative,
        &base_bytes,
        b"",
        theirs.as_bytes(),
        &ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(fs::read(&path).unwrap(), expected.bytes());
    project.git(&["add", "--", &relative]);
    project.git(&["commit", "--quiet", "-m", "retain conflict for review"]);
    assert_eq!(assert_record(&project, &relative), expected.bytes());
    project.git(&["checkout", "--quiet", "-b", "replay", base.trim()]);
    let picked = git_output(project.root(), &["cherry-pick", deletion.trim()]);
    assert!(picked.status.success(), "{}", stderr(&picked));
    let retraction = collaborator.git(&["rev-parse", "HEAD"]);
    let picked = git_output(project.root(), &["cherry-pick", retraction.trim()]);
    assert!(!picked.status.success());
    assert_eq!(fs::read(&path).unwrap(), expected.bytes());
    project.git(&["add", "--", &relative]);
    project.git(&["-c", "core.editor=true", "cherry-pick", "--continue"]);
    assert_eq!(assert_record(&project, &relative), expected.bytes());
    project.git(&["fsck", "--full", "--strict"]);
    assert_eq!(project.git(&["status", "--porcelain"]), "");
}

#[test]
fn rebase_keeps_a_new_record_and_does_not_stop_again_when_only_carrying_it() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    comment(&project, &input, "alice", "contested");
    let path = project.entity_files().remove(0);
    let relative = relative_path(&project, &path);
    let base = project.git(&["rev-parse", "HEAD"]);
    let base_bytes = fs::read(&path).unwrap();
    let changed = String::from_utf8(base_bytes.clone())
        .unwrap()
        .replace("\"status\":\"active\"", "\"status\":\"retracted\"");
    fs::write(&path, &changed).unwrap();
    project.git(&["commit", "--quiet", "-am", "retract contested claim"]);
    let element = EntityPath::parse(&relative).unwrap().element();
    fs::write(&path, &base_bytes).unwrap();
    project.git(&["commit", "--quiet", "-am", "reactivate the same claim"]);
    let branch = project.git(&["branch", "--show-current"]);
    project.git(&["checkout", "--quiet", "-b", "upstream", base.trim()]);
    fs::write(&path, b"").unwrap();
    project.git(&["commit", "--quiet", "-am", "delete contested claim"]);
    project.git(&["checkout", "--quiet", branch.trim()]);
    let rebased = git_output(project.root(), &["rebase", "upstream"]);
    assert!(
        !rebased.status.success(),
        "first step introduces a conflict"
    );
    let read = EntityFile::parse(
        element,
        &fs::read(&path).unwrap(),
        &ResourceBounds::default(),
    )
    .unwrap();
    assert_eq!(read.records().len(), 1);
    project.git(&["add", "--", &relative]);
    let continued = git_output(
        project.root(),
        &["-c", "core.editor=true", "rebase", "--continue"],
    );
    assert!(
        continued.status.success(),
        "carried evidence must not stop the second step: {}",
        stderr(&continued)
    );
    let committed = assert_record(&project, &relative);
    let read = EntityFile::parse(element, &committed, &ResourceBounds::default()).unwrap();
    let original = EntityFile::parse(element, &base_bytes, &ResourceBounds::default()).unwrap();
    assert_eq!(read.claims(), original.claims());
    project.git(&["fsck", "--full", "--strict"]);
    assert_eq!(project.git(&["status", "--porcelain"]), "");
}

#[test]
fn opposite_merge_directions_and_a_criss_cross_virtual_base_keep_identical_evidence() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    comment(&project, &input, "alice", "contested");
    let path = project.entity_files().remove(0);
    let relative = relative_path(&project, &path);
    let collaborator = project.clone_project();
    let changed = fs::read_to_string(&path)
        .unwrap()
        .replace("\"status\":\"active\"", "\"status\":\"retracted\"");
    fs::write(collaborator.root().join(&relative), changed).unwrap();
    collaborator.git(&["commit", "--quiet", "-am", "retract contested claim"]);
    fs::write(&path, b"").unwrap();
    project.git(&["commit", "--quiet", "-am", "delete contested claim"]);
    let deletion = project.git(&["rev-parse", "HEAD"]);
    project.git(&[
        "fetch",
        "--quiet",
        &collaborator.root().to_string_lossy(),
        "HEAD",
    ]);
    let forward = git_output(project.root(), &["merge", "--no-edit", "FETCH_HEAD"]);
    assert!(!forward.status.success());
    project.git(&["add", "--", &relative]);
    project.git(&["commit", "--quiet", "-m", "retain forward conflict"]);
    let expected = assert_record(&project, &relative);
    collaborator.git(&[
        "fetch",
        "--quiet",
        &project.root().to_string_lossy(),
        "HEAD",
    ]);
    collaborator.succeed(&["status"]);
    let backward = git_output(
        collaborator.root(),
        &["merge", "--no-edit", deletion.trim()],
    );
    assert!(!backward.status.success());
    collaborator.git(&["add", "--", &relative]);
    collaborator.git(&["commit", "--quiet", "-m", "retain backward conflict"]);
    assert_eq!(assert_record(&collaborator, &relative), expected);
    project.git(&[
        "fetch",
        "--quiet",
        &collaborator.root().to_string_lossy(),
        "HEAD",
    ]);
    let bases = project.git(&["merge-base", "--all", "HEAD", "FETCH_HEAD"]);
    assert_eq!(bases.lines().count(), 2, "real criss-cross ancestry");
    let merged = git_output(project.root(), &["merge", "--no-edit", "FETCH_HEAD"]);
    assert!(
        merged.status.success(),
        "carried conflict remains clean: {}",
        stderr(&merged)
    );
    assert_eq!(assert_record(&project, &relative), expected);
    project.git(&["fsck", "--full", "--strict"]);
    assert_eq!(project.git(&["status", "--porcelain"]), "");
}
