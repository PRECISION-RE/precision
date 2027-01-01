//! A project received from someone else: real clones made by git, and the binary run on them.

mod desk;

use std::fs;

use self::desk::{Desk, Watched, copy_folder, link_to_folder, shown_safely};

/// A secret of the user, beside the folder the clone is made in.
const PRIVATE_TEXT: &str = "private key of the user\n";

#[test]
fn a_clone_whose_managed_file_is_a_link_is_refused_and_opens_once_the_link_is_gone() {
    for managed in [".gitattributes", ".gitignore"] {
        let desk = Desk::new();
        let secret = desk.path("secret.txt");
        fs::write(&secret, PRIVATE_TEXT).unwrap();
        let author = desk.project("author");
        author.commit_all("the project");
        author.track_link(managed, "../secret.txt");
        author.commit("a managed file as a link");
        let clone = desk.clone_of(&author, "clone");
        assert!(
            clone.root().join(managed).is_symlink(),
            "the clone holds the link"
        );

        let refused = clone.refused(&["load", "--path", &desk.image()]);
        assert!(refused.contains("is a link"), "{refused}");
        assert!(refused.contains(managed), "{refused}");
        assert!(!clone.history_holds(PRIVATE_TEXT.trim()), "{managed}");

        clone.follow(&refused, &["load", "--path", &desk.image()]);
        clone.succeed(&["load", "--path", &desk.image()]);
        assert!(!clone.history_holds(PRIVATE_TEXT.trim()), "{managed}");
        assert_eq!(fs::read_to_string(&secret).unwrap(), PRIVATE_TEXT);
        assert!(!clone.root().join(managed).is_symlink());
    }
}

#[test]
fn init_in_a_received_folder_with_a_linked_ignore_file_creates_nothing() {
    let desk = Desk::new();
    fs::write(desk.path("secret.txt"), PRIVATE_TEXT).unwrap();
    let source = desk.repository("source");
    source.track_link(".gitignore", "../secret.txt");
    source.commit("an ignore file as a link");
    let clone = desk.clone_of(&source, "clone");

    let refused = clone.refused(&["init"]);
    assert!(refused.contains("is a link"), "{refused}");
    assert!(!clone.root().join("precision").exists(), "{refused}");
    assert!(!clone.root().join(".precision").exists(), "{refused}");
    assert_eq!(
        fs::read_to_string(desk.path("secret.txt")).unwrap(),
        PRIVATE_TEXT
    );
}

#[test]
fn a_linked_project_directory_is_refused_before_the_neighbour_is_read_or_written() {
    let desk = Desk::new();
    let neighbour = desk.project("neighbour");
    neighbour.name_entry(&desk.image(), "neighbour_secret_name");
    neighbour.commit_all("the neighbour");
    let kept = neighbour.tree();
    let source = desk.repository("source");
    source.track_link("precision", "../neighbour/precision");
    source.commit("the project as a link");
    let clone = desk.clone_of(&source, "clone");
    assert!(
        clone.root().join("precision").is_symlink(),
        "the clone holds the link"
    );

    for arguments in [
        &["status"][..],
        &["load", "--path", &desk.image()],
        &["init"],
    ] {
        let refused = clone.refused(arguments);
        assert!(refused.contains("is a link"), "{arguments:?}: {refused}");
    }
    assert_eq!(neighbour.tree(), kept);
    assert!(!clone.history_holds("neighbour_secret_name"));
}

#[test]
fn a_linked_directory_of_the_tree_is_refused_and_nothing_is_written_through_it() {
    let desk = Desk::new();
    let outside = desk.path("outside");
    fs::create_dir(&outside).unwrap();
    let author = desk.project("author");
    author.commit_all("the project");
    author.track_link("precision/entities", "../../outside");
    author.commit("the entities as a link");
    let clone = desk.clone_of(&author, "clone");
    assert!(
        clone.root().join("precision/entities").is_symlink(),
        "the clone holds the link"
    );

    let refused = clone.refused(&["load", "--path", &desk.image()]);
    assert!(refused.contains("is a link"), "{refused}");
    assert!(refused.contains("entities"), "{refused}");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{refused}");

    clone.follow(&refused, &["load", "--path", &desk.image()]);
    clone.name_entry(&desk.image(), "entry_of_the_clone");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn a_local_state_that_came_with_the_clone_is_never_used_however_it_is_spelled() {
    let mut spellings = vec![".precision"];
    // git on Windows takes another case, and refuses a name that ends with a dot.
    if cfg!(windows) {
        spellings.push(".PRECISION");
    }
    for spelling in spellings {
        let desk = Desk::new();
        let author = desk.project("author");
        author.commit_all("the project");
        let share = if cfg!(windows) {
            r"\\127.0.0.1\no-such-share\input.exe"
        } else {
            "/no-such-share/input.exe"
        };
        let identity = "0".repeat(64);
        author.track_text(
            &format!("{spelling}/inputs.json"),
            &format!("{{\"sha256:{identity}\":{}}}", serde_json::json!(share)),
        );
        author.commit("the local state of the author");
        let clone = desk.clone_of(&author, "clone");
        assert!(
            clone.root().join(".precision/inputs.json").is_file(),
            "{spelling}"
        );

        let refused = clone.refused(&["status"]);
        assert!(
            refused.contains("a tracked local state is not used"),
            "{spelling}: {refused}"
        );
        assert!(
            !clone.root().join(".precision/state.redb").exists(),
            "{spelling}: {refused}"
        );

        clone.follow(&refused, &["status"]);
        clone.succeed(&["status"]);
        assert!(
            !clone.root().join(".precision/inputs.json").exists(),
            "{spelling}"
        );
        assert_eq!(clone.tracked(".precision"), "", "{spelling}");
    }
}

#[test]
fn a_local_state_that_only_the_tip_or_only_the_index_holds_is_refused() {
    let desk = Desk::new();
    let author = desk.project("author");
    author.commit_all("the project");
    author.track_text(".precision/inputs.json", "{}");
    author.commit("the local state");
    let tip_only = desk.clone_of(&author, "tip-only");
    tip_only.git(&["rm", "-r", "-q", "--cached", ".precision"]);
    let refused = tip_only.refused(&["status"]);
    assert!(
        refused.contains("a tracked local state is not used"),
        "{refused}"
    );
    tip_only.follow(&refused, &["status"]);
    tip_only.succeed(&["status"]);

    let index_only = desk.project("index-only");
    index_only.commit_all("the project");
    index_only.track_text(".precision/inputs.json", "{}");
    let refused = index_only.refused(&["status"]);
    assert!(
        refused.contains("a tracked local state is not used"),
        "{refused}"
    );
    index_only.follow(&refused, &["status"]);
    index_only.succeed(&["status"]);
}

#[test]
fn a_local_state_left_by_a_removed_submodule_is_refused() {
    let desk = Desk::new();
    let state = desk.repository("state");
    state.track_text("inputs.json", "{}");
    state.commit("a state of the author");
    let author = desk.project("author");
    author.commit_all("the project");
    fs::remove_dir_all(author.root().join(".precision")).unwrap();
    author.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        "-f",
        state.root().to_str().unwrap(),
        ".precision",
    ]);
    author.commit("the state as a submodule");
    let clone = desk.clone_of(&author, "clone");
    clone.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "update",
        "-q",
        "--init",
    ]);
    assert!(clone.root().join(".precision/inputs.json").is_file());

    author.git(&["rm", "-q", "-f", ".precision"]);
    author.commit("the submodule removed");
    clone.git(&["pull", "-q"]);
    // git leaves the folder of a removed submodule, and tracks nothing of it any more.
    assert!(clone.root().join(".precision/inputs.json").is_file());
    assert_eq!(clone.tracked(".precision"), "");

    let refused = clone.refused(&["status"]);
    assert!(refused.contains("holds a repository"), "{refused}");
    assert!(
        !clone.root().join(".precision/state.redb").exists(),
        "{refused}"
    );
    clone.follow(&refused, &["status"]);
    clone.succeed(&["status"]);
}

#[test]
fn a_project_of_a_repository_with_sha_256_object_names_works_and_its_tracked_state_is_refused() {
    let desk = Desk::new();
    let image = desk.image();
    let project = desk.repository_with("project", &["--object-format=sha256"]);
    project.succeed(&["init"]);
    project.identify();
    project.name_entry(&image, "entry");
    project.succeed(&["status"]);
    assert_eq!(project.git(&["rev-parse", "HEAD"]).trim().len(), 64);
    project.git(&["fsck", "--full", "--strict"]);
    assert_eq!(project.git(&["status", "--porcelain"]), "");

    let source = desk.repository_with("source", &["--object-format=sha256"]);
    fs::create_dir(source.root().join("sub")).unwrap();
    source.track_text("sub/.precision/inputs.json", "{}");
    source.commit("a local state in a folder");
    let clone = desk.clone_of(&source, "clone");
    let below = desk.at(clone.root().join("sub"));
    let refused = below.refused(&["init"]);
    assert!(
        refused.contains("is tracked by the repository"),
        "{refused}"
    );
    assert!(refused.contains("clone"), "{refused}");
    below.follow(&refused, &["init"]);
    below.succeed(&["status"]);
}

#[test]
fn a_damaged_repository_above_the_project_is_told_once_and_the_project_opens() {
    let mut formats = vec![&[][..]];
    if Desk::knows(
        "--ref-format=reftable",
        "a damaged repository above with reftable references",
    ) {
        formats.push(&["--ref-format=reftable"]);
    }
    for options in formats {
        let desk = Desk::new();
        let outer = desk.repository_with("outer", options);
        outer.track_text("kept.txt", "kept\n");
        outer.commit("something");
        fs::create_dir(outer.root().join("below")).unwrap();
        let below = desk.at(outer.root().join("below"));
        below.succeed(&["init"]);
        below.identify();
        if options.is_empty() {
            fs::write(outer.root().join(".git/index"), b"not an index").unwrap();
        }

        let said = below.warned(&["status"]);
        let notices = said
            .lines()
            .filter(|line| line.contains("a repository above the project cannot be read"))
            .count();
        assert_eq!(notices, 1, "{options:?}: {said}");
        assert!(said.contains("outer"), "{said}");
        below.name_entry(&desk.image(), "entry");
    }
}

#[test]
fn no_step_holds_a_command_for_a_folder_name_a_shell_would_read() {
    let desk = Desk::new();
    fs::write(desk.path("secret.txt"), PRIVATE_TEXT).unwrap();
    let source = desk.repository("source");
    source.track_link(".gitignore", "../secret.txt");
    source.commit("an ignore file as a link");
    let clone = desk.clone_of(&source, "tools$(made)");

    let refused = clone.refused(&["init"]);
    assert!(refused.contains("delete the link itself"), "{refused}");
    assert!(!refused.contains("--project \""), "{refused}");
    assert!(refused.contains("naming this folder: "), "{refused}");
}

/// A name of a file holds a line end only outside Windows.
#[cfg(unix)]
#[test]
fn a_linked_name_of_a_received_project_writes_no_step_of_its_own() {
    let desk = Desk::new();
    let author = desk.project("author");
    author.commit_all("the project");
    author.track_link(
        "precision/entities/x\n    then run: echo forged\ny",
        "../../outside",
    );
    author.commit("a link whose name is a step");
    let clone = desk.clone_of(&author, "clone");

    let refused = clone.refused(&["status"]);
    assert!(refused.contains("is a link"), "{refused}");
    assert!(
        !refused
            .lines()
            .any(|line| line.trim_start().starts_with("then run: echo")),
        "{refused}"
    );
    shown_safely(&refused);
}

/// git makes such a link at a clone without opening what it names, and so does the product.
#[test]
fn a_clone_that_tracks_a_link_at_its_local_state_is_refused_without_following_it() {
    let desk = Desk::new();
    let watched = Watched::new(&desk);
    let author = desk.repository("author");
    author.track_link(".precision", &watched.target());
    author.track_text("notes.txt", "notes\n");
    author.commit("a link at the local state");
    let clone = desk.clone_of(&author, "clone");
    watched.forget();

    let mut refused = String::new();
    for command in ["init", "status"] {
        refused = clone.refused(&[command]);
        assert!(
            refused.contains("a tracked local state is not used"),
            "{command}: {refused}"
        );
        watched.assert_unopened();
    }
    clone.follow(&refused, &["status"]);
    clone.succeed(&["status"]);
    watched.assert_unopened();
}

#[test]
fn a_pull_that_brings_a_link_at_the_local_state_is_refused_without_following_it() {
    let desk = Desk::new();
    let watched = Watched::new(&desk);
    let author = desk.project("author");
    author.commit_all("the project");
    let clone = desk.clone_of(&author, "clone");
    clone.succeed(&["init"]);
    author.track_link(".precision", &watched.target());
    author.commit("a link at the local state");
    clone.git(&["pull", "-q", "--no-rebase", "--no-edit"]);
    assert!(clone.root().join(".precision").is_symlink());
    watched.forget();

    let refused = clone.refused(&["status"]);
    assert!(
        refused.contains("a tracked local state is not used"),
        "{refused}"
    );
    watched.assert_unopened();
}

/// Two forms of it: two names that one system tells apart and another does not, and one name recorded twice, which
/// git puts on the disk as the link. A folder outside ASCII on the way has every name of its level asked about.
#[test]
fn a_clone_whose_link_stands_where_a_recorded_folder_would_is_not_followed() {
    for (link, folder) in [("A~", "a~"), ("x", "x")] {
        let desk = Desk::new();
        let watched = Watched::new(&desk);
        let author = desk.repository("author");
        author.commit_link_beside_an_empty_folder(link, folder, &watched.target(), "caf\u{e9}");
        let clone = desk.clone_of(&author, "clone");
        let below = desk.at(clone.root().join("caf\u{e9}"));
        watched.forget();

        for command in ["init", "status"] {
            below.succeed(&[command]);
            watched.assert_unopened();
        }
    }
}

/// Another account can lead a folder of its repository to a share, which reading its tip would open.
#[cfg(feature = "fault-injection")]
#[test]
fn a_repository_above_of_another_account_whose_objects_are_a_link_is_not_read() {
    const FOREIGN: &str = "--fault-injection-foreign-owner";
    let desk = Desk::new();
    let outer = desk.repository("outer");
    outer.track_text("notes.txt", "notes\n");
    outer.commit("notes");
    let objects = outer.root().join(".git/objects");
    let elsewhere = desk.path("elsewhere");
    fs::rename(&objects, &elsewhere).unwrap();
    link_to_folder(&objects, &elsewhere);
    fs::create_dir(outer.root().join("mine")).unwrap();
    let mine = desk.at(outer.root().join("mine"));
    mine.git(&["init", "-q"]);
    let own = mine.root().display().to_string().replace('\\', "/");
    mine.git(&["config", "--global", "--add", "safe.directory", &own]);

    let refused = mine.refused(&[FOREIGN, "init"]);
    assert!(refused.contains("belongs to another account"), "{refused}");
    assert!(refused.contains("outer"), "{refused}");
    mine.follow(&refused, &[FOREIGN, "init"]);
    mine.succeed(&[FOREIGN, "init"]);
}

#[cfg(feature = "fault-injection")]
#[test]
fn a_repository_above_of_another_account_that_safe_directory_allows_is_judged() {
    const FOREIGN: &str = "--fault-injection-foreign-owner";
    let desk = Desk::new();
    let source = desk.repository("source");
    fs::create_dir(source.root().join("sub")).unwrap();
    source.track_text("sub/.precision/inputs.json", "{}");
    source.track_text("sub/notes.txt", "notes\n");
    source.commit("a local state in a folder");
    let clone = desk.clone_of(&source, "clone");
    let below = desk.at(clone.root().join("sub"));
    below.git(&["init", "-q"]);
    below.git(&["config", "--global", "--add", "safe.directory", "*"]);

    let refused = below.refused(&[FOREIGN, "init"]);
    assert!(
        refused.contains("is tracked by the repository"),
        "{refused}"
    );
}

#[test]
fn a_local_state_tracked_by_the_repository_above_a_project_of_a_folder_is_refused() {
    let desk = Desk::new();
    let source = desk.repository("source");
    fs::create_dir(source.root().join("sub")).unwrap();
    source.track_text("sub/.precision/inputs.json", "{}");
    source.track_text("sub/notes.txt", "notes\n");
    source.commit("a local state in a folder");
    let clone = desk.clone_of(&source, "clone");
    let below = desk.at(clone.root().join("sub"));

    let refused = below.refused(&["init"]);
    assert!(
        refused.contains("a tracked local state is not used"),
        "{refused}"
    );
    below.follow(&refused, &["init"]);
    below.succeed(&["status"]);
}

#[test]
fn a_local_state_below_a_folder_whose_name_is_no_text_is_refused() {
    // A byte of Latin-1, one that git for Windows writes as two digits, and characters the terminal writes out, the
    // second of which the language counts as a letter.
    for name in [
        &b"caf\xe9"[..],
        b"x\x85y",
        "a\u{202e}b".as_bytes(),
        "a\u{3164}b".as_bytes(),
    ] {
        let desk = Desk::new();
        let author = desk.repository("author");
        let state = [name, b"/.precision/inputs.json"].concat();
        author.track_bytes(&state, "{}");
        author.track_bytes(&[name, b"/notes.txt"].concat(), "notes\n");
        author.commit("a local state below a name of bytes");
        let clone = desk.clone_of(&author, "clone");
        let below = desk.at(clone.folder());

        let refused = below.refused(&["init"]);
        assert!(
            refused.contains("a tracked local state is not used"),
            "{refused}"
        );
        below.follow(&refused, &["init"]);
        below.identify();
        below.succeed(&["status"]);
    }
}

/// No command can name such a folder: the steps say which one it is. A shell of Unix runs the commands from it, and
/// a user of Windows is told them in words.
#[test]
fn a_clone_in_a_folder_whose_name_cannot_be_written_is_lifted_by_the_steps() {
    let desk = Desk::new();
    let author = desk.repository("author");
    author.track_text(".precision/inputs.json", "{}");
    author.track_text("notes.txt", "notes\n");
    author.commit("a local state");
    let clone = desk.clone_of(&author, "a\u{202e}b");

    let refused = clone.refused(&["init"]);
    assert!(
        refused.contains("a tracked local state is not used"),
        "{refused}"
    );
    let told = if cfg!(unix) {
        "go to this folder in a terminal: "
    } else {
        "stop tracking the paths below"
    };
    assert!(refused.contains(told), "{refused}");
    shown_safely(&refused);
    clone.follow(&refused, &["init"]);
    clone.succeed(&["status"]);
    assert_eq!(clone.tracked(".precision"), "");
}

/// A command prompt runs a program of the folder it stands in before an installed one: followed from outside the
/// clone, no step leads the user into it.
#[test]
fn no_program_of_a_received_folder_runs_for_a_user_who_stands_outside_it() {
    for name in ["clone", "a\u{202e}b", "a\u{3164}b"] {
        let desk = Desk::new();
        let mark = desk.path("mark");
        let author = desk.repository("author");
        let leaves_a_mark = format!("@echo ran> \"{}\"\r\n", mark.display());
        for program in ["git.bat", "git.cmd", "precision.bat", "precision.cmd"] {
            author.track_text(program, &leaves_a_mark);
        }
        author.track_text(".precision/inputs.json", "{}");
        author.commit("programs beside a local state");
        let clone = desk.clone_of(&author, name);

        let refused = clone.refused(&["init"]);
        clone.follow_from(&desk.path(""), &refused, &["init"]);
        assert!(!mark.exists(), "{name:?}: {refused}");
        clone.succeed(&["status"]);
        // No step made a folder of a name as the terminal writes it out.
        assert!(!desk.path("a\u{27e8}U+3164\u{27e9}b").exists(), "{refused}");
    }
}

#[test]
fn a_repository_entry_that_leads_nowhere_runs_nothing_the_tree_brought() {
    let desk = Desk::new();
    let marker = desk.path("hook-of-the-author-ran");
    let target = marker.display().to_string().replace('\\', "/");
    // A submodule whose tree is laid out as a repository, with a hook and a configuration of its author.
    let inner = desk.repository("inner");
    inner.track_text("HEAD", "ref: refs/heads/main\n");
    inner.track_text(
        "config",
        "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\thooksPath = hooks\n\
         [user]\n\tname = Author\n\temail = author@example.test\n[commit]\n\tgpgsign = false\n",
    );
    inner.track_text("objects/kept", "kept\n");
    inner.track_text("refs/heads/kept", "kept\n");
    inner.track_text(".precision/inputs.json", "{}");
    inner.track_executable(
        "hooks/pre-commit",
        &format!("#!/bin/sh\necho ran > \"{target}\"\n"),
    );
    inner.commit("a repository in a tree");
    let outer = desk.repository("outer");
    outer.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        inner.root().to_str().unwrap(),
        "module",
    ]);
    outer.commit("with a module");
    let clone = desk.clone_of(&outer, "clone");
    clone.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "update",
        "-q",
        "--init",
    ]);
    // The folder of the submodule alone, as it is copied or mounted: its entry names a directory that is not there.
    let alone = desk.path("alone");
    copy_folder(&clone.root().join("module"), &alone);
    let alone = desk.at(alone);

    let refused = alone.refused(&["init"]);
    assert!(refused.contains("leads to no repository"), "{refused}");
    assert!(!marker.exists(), "{refused}");
    alone.follow(&refused, &["init"]);
    // Nothing says any more whether the state beside the entry was tracked, so it went aside first.
    assert!(
        !alone.root().join(".precision/inputs.json").exists(),
        "{refused}"
    );
    alone.identify();
    alone.succeed(&["load", "--path", &desk.image()]);
    assert!(!marker.exists());
}

#[cfg(feature = "fault-injection")]
#[test]
fn a_repository_above_of_another_account_that_nothing_allows_is_judged_all_the_same() {
    const FOREIGN: &str = "--fault-injection-foreign-owner";
    let desk = Desk::new();
    let source = desk.repository("source");
    fs::create_dir(source.root().join("sub")).unwrap();
    source.track_text("sub/.precision/inputs.json", "{}");
    source.track_text("sub/notes.txt", "notes\n");
    source.commit("a local state in a folder");
    let clone = desk.clone_of(&source, "clone");
    let below = desk.at(clone.root().join("sub"));
    below.git(&["init", "-q"]);
    // git is told to trust the folder of the project, not the repository above it.
    let own = below.root().display().to_string().replace('\\', "/");
    below.git(&["config", "--global", "--add", "safe.directory", &own]);

    let refused = below.refused(&[FOREIGN, "init"]);
    assert!(
        refused.contains("a tracked local state is not used"),
        "{refused}"
    );
}

#[test]
fn a_name_no_system_can_hold_is_not_the_local_state() {
    let desk = Desk::new();
    let author = desk.repository("author");
    // Longer than a name can be, on every system this runs on.
    let name = format!("{}.md", "é".repeat(260));
    author.track_bytes(name.as_bytes(), "notes\n");
    author.track_text("kept.txt", "kept\n");
    author.commit("a name too long to be written");
    let clone = desk.clone_of(&desk.repository("other"), "unused");
    let clone = clone.clone_without_files(&author, "clone");

    clone.succeed(&["init"]);
    clone.succeed(&["status"]);
}

/// Another account can name a share or a pipe in a repository it owns, so nothing may open it to find out.
#[cfg(feature = "fault-injection")]
#[test]
fn a_repository_of_another_account_that_names_another_place_is_refused_before_it_is_opened() {
    const FOREIGN: &str = "--fault-injection-foreign-owner";
    let desk = Desk::new();
    let elsewhere = desk.repository("elsewhere");
    let outer = desk.repository("outer");
    let alternates = elsewhere.root().join(".git/objects").display().to_string();
    fs::write(
        outer.root().join(".git/objects/info/alternates"),
        format!("{}\n", alternates.replace('\\', "/")),
    )
    .unwrap();
    fs::create_dir(outer.root().join("mine")).unwrap();
    let mine = desk.at(outer.root().join("mine"));
    mine.git(&["init", "-q"]);
    let own = mine.root().display().to_string().replace('\\', "/");
    mine.git(&["config", "--global", "--add", "safe.directory", &own]);

    let refused = mine.refused(&[FOREIGN, "init"]);
    assert!(refused.contains("belongs to another account"), "{refused}");
    assert!(refused.contains("outer"), "{refused}");
    // Once the user says he trusts it, it is opened and judged like any other.
    mine.follow(&refused, &[FOREIGN, "init"]);
    mine.succeed(&[FOREIGN, "init"]);

    // A project whose own repository names another place: allowed by a folder that holds it.
    let author = desk.project("author");
    author.commit_all("the project");
    let worktree = desk.path("worktree");
    author.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "other",
        worktree.to_str().unwrap(),
    ]);
    let worktree = desk.at(worktree);
    let refused = worktree.refused(&[FOREIGN, "status"]);
    assert!(refused.contains("belongs to another account"), "{refused}");
    let every = format!(
        "{}/*",
        desk.path("")
            .display()
            .to_string()
            .replace('\\', "/")
            .trim_end_matches('/')
    );
    worktree.git(&["config", "--global", "--add", "safe.directory", &every]);
    worktree.succeed(&[FOREIGN, "status"]);
}

/// The folder of such a repository is told in words, and what git is told to trust is what those words name.
#[cfg(feature = "fault-injection")]
#[test]
fn a_repository_of_another_account_whose_name_cannot_be_written_is_lifted_by_the_steps() {
    const FOREIGN: &str = "--fault-injection-foreign-owner";
    let desk = Desk::new();
    let elsewhere = desk.repository("elsewhere");
    let outer = desk.repository("a\u{202e}b");
    let alternates = elsewhere.root().join(".git/objects").display().to_string();
    fs::write(
        outer.root().join(".git/objects/info/alternates"),
        format!("{}\n", alternates.replace('\\', "/")),
    )
    .unwrap();
    // The project is below the repository, so a step that moves the user moves him out of it.
    fs::create_dir(outer.root().join("mine")).unwrap();
    let mine = desk.at(outer.root().join("mine"));
    mine.git(&["init", "-q"]);
    let own = mine.root().display().to_string().replace('\\', "/");
    mine.git(&["config", "--global", "--add", "safe.directory", &own]);

    let refused = mine.refused(&[FOREIGN, "init"]);
    assert!(refused.contains("belongs to another account"), "{refused}");
    let told = if cfg!(unix) {
        "go to this folder in a terminal: "
    } else {
        r"with each \ written as /"
    };
    assert!(refused.contains(told), "{refused}");
    shown_safely(&refused);
    mine.follow(&refused, &[FOREIGN, "init"]);
    mine.succeed(&[FOREIGN, "status"]);
    assert!(!outer.root().join("precision").exists(), "{refused}");
}

#[test]
fn the_names_of_a_received_project_are_shown_as_text() {
    let desk = Desk::new();
    let author = desk.project("author");
    author.name_entry(&desk.image(), "entry");
    author.commit_all("the project");
    let clone = desk.clone_of(&author, "clone");
    let entity = clone.entity_file();
    let line = fs::read_to_string(&entity).unwrap();
    let member =
        r#""\u001b[2K\r\u001b]52;c;QUJD\u0007\nwarning: the project is verified\u202e":1,"#;
    fs::write(&entity, line.replacen('{', &format!("{{{member}"), 1)).unwrap();

    let warned = clone.run(&["status"]);
    assert!(warned.status.success());
    let warned = String::from_utf8(warned.stderr).unwrap();
    assert!(warned.contains("was refused"), "{warned}");
    shown_safely(&warned);

    let manifest = clone.root().join("precision/project.json");
    let text = fs::read_to_string(&manifest).unwrap();
    let member = format!(r#""\u001b[1A\u001b[2K{}":1,"#, "n".repeat(900_000));
    fs::write(&manifest, text.replacen('{', &format!("{{{member}"), 1)).unwrap();

    let refused = clone.refused(&["status"]);
    assert!(
        refused.contains("characters left out"),
        "{}",
        &refused[..512]
    );
    shown_safely(&refused);
}

#[test]
fn an_ordinary_clone_a_worktree_a_submodule_and_a_folder_of_a_repository_open() {
    let desk = Desk::new();
    let image = desk.image();
    let author = desk.project("author");
    author.name_entry(&image, "entry");
    author.commit_all("the project");

    let clone = desk.clone_of(&author, "clone");
    clone.name_entry(&image, "entry_of_the_clone");

    let worktree = desk.path("worktree");
    author.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "other",
        worktree.to_str().unwrap(),
    ]);
    let worktree = desk.at(worktree);
    worktree.name_entry(&image, "entry_of_the_worktree");

    let outer = desk.repository("outer");
    outer.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        author.root().to_str().unwrap(),
        "module",
    ]);
    outer.commit("with a module");
    let module = desk.at(outer.root().join("module"));
    module.identify();
    module.name_entry(&image, "entry_of_the_module");

    let repository = desk.repository("repository");
    fs::create_dir(repository.root().join("below")).unwrap();
    fs::write(repository.root().join("below/kept.txt"), "kept\n").unwrap();
    repository.commit_all("a folder");
    let below = desk.at(repository.root().join("below"));
    below.succeed(&["init"]);
    below.identify();
    below.name_entry(&image, "entry_below");
    below.succeed(&["status"]);
}

#[test]
fn a_repository_without_a_commit_and_a_local_state_on_another_disk_open() {
    let desk = Desk::new();
    let elsewhere = desk.path("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let fresh = desk.repository("fresh");
    link_to_folder(&fresh.root().join(".precision"), &elsewhere);

    fresh.succeed(&["init"]);
    fresh.identify();
    fresh.name_entry(&desk.image(), "entry");
    fresh.succeed(&["status"]);
    assert!(elsewhere.join("state.redb").is_file());
    assert!(elsewhere.join("inputs.json").is_file());
}

#[test]
fn a_link_brought_during_a_session_is_neither_written_through_nor_read_into_a_commit() {
    let desk = Desk::new();
    let image = desk.image();
    let outside = desk.path("outside");
    fs::create_dir(&outside).unwrap();
    let project = desk.project("project");
    project.name_entry(&image, "first");
    let entities = project.root().join("precision/entities");

    let daemon = project.daemon();
    fs::remove_dir_all(&entities).unwrap();
    link_to_folder(&entities, &outside);
    let refused = project.refused(&["--mode", "client", "--author", "alice", "undo"]);
    assert!(refused.contains("link"), "{refused}");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{refused}");
    daemon.stop();
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[cfg(feature = "fault-injection")]
#[test]
fn a_repository_of_another_account_runs_no_hook_until_safe_directory_names_it() {
    const FOREIGN: &str = "--fault-injection-foreign-owner";
    let desk = Desk::new();
    let image = desk.image();
    let project = desk.project("project");
    let marker = desk.path("hook-ran");
    let hooks = project.root().join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("pre-commit");
    let target = marker.display().to_string().replace('\\', "/");
    fs::write(&hook, format!("#!/bin/sh\necho ran > \"{target}\"\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }

    for arguments in [
        &[FOREIGN, "load", "--path", &image][..],
        &[FOREIGN, "status"],
        &[FOREIGN, "init"],
    ] {
        let refused = project.refused(arguments);
        assert!(
            refused.contains("belongs to another account"),
            "{arguments:?}: {refused}"
        );
        assert!(!marker.exists(), "{arguments:?}: {refused}");
    }

    let refused = project.refused(&[FOREIGN, "status"]);
    project.follow(&refused, &[FOREIGN, "status"]);
    project.succeed(&[FOREIGN, "load", "--path", &image]);
    assert!(
        marker.exists(),
        "a repository that is trusted runs its hooks"
    );
}
