use std::ffi::OsStr;
use std::fs;
use std::io::Read;
use std::path::Path;

use precision_no_follow::{
    Folder, LinkRefused, LookError, Reader, hold, hold_for_writing, look, look_below, open,
    open_file, same_entry, same_folder,
};

/// A link to a folder that needs no right of its own: a junction on Windows, a symbolic link elsewhere.
fn link_folder(link: &Path, target: &Path) {
    #[cfg(windows)]
    {
        // The command prompt reads a forward slash as the start of a switch.
        let status = std::process::Command::new("cmd")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(link.components().collect::<std::path::PathBuf>())
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
}

fn link_file(link: &Path, target: &Path) {
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(target, link).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// A folder of the user with a secret beside it, and links of each kind inside it.
struct Planted {
    desk: tempfile::TempDir,
}

impl Planted {
    fn new() -> Self {
        let desk = tempfile::tempdir().unwrap();
        fs::create_dir_all(desk.path().join("outside")).unwrap();
        fs::write(desk.path().join("outside/secret.txt"), "secret").unwrap();
        fs::create_dir_all(desk.path().join("root/tree/kept")).unwrap();
        fs::write(desk.path().join("root/tree/kept/file.txt"), "kept").unwrap();
        Self { desk }
    }

    fn root(&self) -> std::path::PathBuf {
        self.desk.path().join("root")
    }

    fn outside(&self) -> std::path::PathBuf {
        self.desk.path().join("outside")
    }
}

fn refused<Found: std::fmt::Debug>(outcome: Result<Found, LookError>) -> LinkRefused {
    match outcome {
        Err(LookError::Linked(refused)) => refused,
        other => panic!("the link was not refused: {other:?}"),
    }
}

#[test]
fn a_tree_without_a_link_is_read_and_written() {
    let planted = Planted::new();
    let root = planted.root();
    look(&root, "tree/kept/file.txt").unwrap();
    look_below(&root, "tree").unwrap();
    look_below(&root, "absent").unwrap();
    look(&root, "absent/below/file").unwrap();
    let mut text = String::new();
    open(&root, "tree/kept/file.txt")
        .unwrap()
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text, "kept");
    assert!(open(&root, "tree/kept/absent").unwrap().is_none());
    assert!(open(&root, "absent/file").unwrap().is_none());
    let held = hold_for_writing(&root, "tree/made/deeper/file").unwrap();
    assert!(root.join("tree/made/deeper").is_dir());
    fs::write(&*held, "written").unwrap();
}

#[test]
fn a_linked_folder_is_refused_wherever_it_stands_on_the_way() {
    let planted = Planted::new();
    let root = planted.root();
    link_folder(&root.join("tree/linked"), &planted.outside());
    for refusal in [
        refused(look(&root, "tree/linked")),
        refused(look(&root, "tree/linked/secret.txt")),
        refused(hold(&root, "tree/linked/new.txt")),
        refused(hold_for_writing(&root, "tree/linked/new/deeper.txt")),
        refused(open(&root, "tree/linked/secret.txt")),
        refused(look_below(&root, "tree")),
    ] {
        assert_eq!(refusal.path(), root.join("tree").join("linked"));
        assert_eq!(refusal.root(), root);
    }
    assert!(!planted.outside().join("new").exists());
}

#[test]
fn a_linked_file_is_neither_opened_nor_taken_for_one() {
    let planted = Planted::new();
    let root = planted.root();
    link_file(
        &root.join("tree/linked.txt"),
        &planted.outside().join("secret.txt"),
    );
    refused(look(&root, "tree/linked.txt"));
    refused(open(&root, "tree/linked.txt"));
    refused(look_below(&root, "tree"));
    let error = open_file(&root.join("tree/linked.txt")).unwrap_err();
    assert!(LinkRefused::carried_by(&error).is_some(), "{error}");
    assert!(LinkRefused::found_in(&error).is_some());
    let held = Folder::root(&root).unwrap();
    let tree = held.folder(OsStr::new("tree")).unwrap().unwrap();
    refused(tree.file(OsStr::new("linked.txt")));
}

#[test]
fn a_link_that_leads_nowhere_is_a_link_all_the_same() {
    let planted = Planted::new();
    let root = planted.root();
    link_file(&root.join("dangling"), &planted.outside().join("absent"));
    refused(look(&root, "dangling"));
    refused(open(&root, "dangling"));
}

#[test]
fn the_folder_the_user_named_may_be_reached_through_a_link_of_his() {
    let planted = Planted::new();
    let named = planted.desk.path().join("named");
    link_folder(&named, &planted.root());
    look_below(&named, "tree").unwrap();
    assert!(open(&named, "tree/kept/file.txt").unwrap().is_some());
}

#[test]
fn only_names_below_the_root_are_looked_at() {
    let planted = Planted::new();
    for relative in ["../outside", "/outside", "tree/../../outside"] {
        assert!(
            matches!(look(&planted.root(), relative), Err(LookError::Io { .. })),
            "{relative}"
        );
    }
}

#[cfg(windows)]
#[test]
fn a_held_folder_cannot_be_moved_away_to_make_room_for_a_link() {
    let planted = Planted::new();
    let root = planted.root();
    let held = hold(&root, "tree/kept/file.txt").unwrap();
    let moved = fs::rename(root.join("tree"), root.join("moved"));
    assert!(moved.is_err(), "{moved:?}");
    assert!(fs::rename(root.join("tree/kept"), root.join("tree/moved")).is_err());
    // What the holder writes there goes on as before.
    fs::write(root.join("tree/kept/other"), "written").unwrap();
    fs::rename(root.join("tree/kept/other"), &*held).unwrap();
    drop(held);
    fs::rename(root.join("tree"), root.join("moved")).unwrap();
}

#[test]
fn entries_are_told_apart_by_what_the_system_holds_not_by_their_spelling() {
    let planted = Planted::new();
    let root = planted.root();
    assert!(same_entry(&root.join("tree"), &root.join("tree/kept/..")).unwrap());
    assert!(!same_entry(&root.join("tree"), &root.join("tree/kept")).unwrap());
    assert!(!same_entry(&root.join("tree"), &root.join("absent")).unwrap());
    let link = root.join("link");
    link_folder(&link, &root.join("tree"));
    assert!(!same_entry(&link, &root.join("tree")).unwrap());
    assert!(same_folder(&link, &root.join("tree")).unwrap());
    #[cfg(windows)]
    for spelling in ["TREE", "tree.", "tree::$INDEX_ALLOCATION"] {
        assert!(
            same_entry(&root.join("tree"), &root.join(spelling)).unwrap(),
            "{spelling}"
        );
    }
}

#[test]
fn a_reader_of_many_files_looks_at_each_folder_and_refuses_a_link_it_meets() {
    let planted = Planted::new();
    let root = planted.root();
    fs::create_dir_all(root.join("tree/other")).unwrap();
    fs::write(root.join("tree/other/file.txt"), "other").unwrap();
    link_folder(&root.join("tree/later"), &planted.outside());
    let mut reader = Reader::new(&root);
    for (relative, expected) in [
        ("tree/kept/file.txt", "kept"),
        ("tree/other/file.txt", "other"),
        ("tree/kept/file.txt", "kept"),
    ] {
        let mut text = String::new();
        reader
            .open(relative)
            .unwrap()
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, expected);
    }
    assert!(reader.open("tree/absent/file.txt").unwrap().is_none());
    refused(reader.open("tree/later/secret.txt"));
}

#[test]
fn nothing_is_below_what_is_a_file() {
    let planted = Planted::new();
    let root = planted.root();
    look(&root, "tree/kept/file.txt/below").unwrap();
    hold_for_writing(&root, "tree/kept/file.txt/below/deeper").unwrap();
    assert!(open(&root, "tree/kept/file.txt/below").unwrap().is_none());
    assert!(open_file(&root.join("tree/kept/file.txt/below")).is_err());
}

#[test]
fn a_name_the_system_cannot_hold_is_the_name_of_no_entry() {
    let planted = Planted::new();
    let root = planted.root();
    // Longer than a name can be, on every system this runs on.
    let long = root.join("é".repeat(260));
    assert!(!same_entry(&root.join("tree"), &long).unwrap());
    assert!(!same_folder(&root.join("tree"), &long).unwrap());
}
