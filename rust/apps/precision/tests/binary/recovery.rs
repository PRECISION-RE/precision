//! The process killed at each cut point of a change and of a checkpoint: the next start recovers a consistent project.

use precision_project::CUT_POINT_NAMES;

use crate::support::{BinaryProject, DaemonProcess, stderr};

mod divergence;

/// The cut point that needs a change of several files at once, which only an import of the tree makes.
const PARTIAL_MATERIALIZATION: &str = "materialization-partial";

/// An address of the code of the small image.
const FIRST_ADDRESS: &str = "0x401000";

/// Another address of the code of the small image.
const SECOND_ADDRESS: &str = "0x401001";

fn element<'a>(input: &'a str, address: &'a str) -> [&'a str; 6] {
    [
        "--element-input",
        input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        address,
    ]
}

fn comment(project: &BinaryProject, input: &str, address: &str, text: &str) {
    let mut arguments = vec!["comment-address"];
    arguments.extend_from_slice(&element(input, address));
    arguments.extend_from_slice(&["--text", text]);
    project.succeed(&arguments);
}

/// Runs `arguments` on the project with the process aborting at `cut_point`; the process must die.
fn run_and_die(project: &BinaryProject, arguments: &[&str], cut_point: &str, environment: bool) {
    let mut command = project.command(arguments);
    if environment {
        command.env("PRECISION_FAULT_INJECTION_CUT_POINT", cut_point);
    } else {
        command.args(["--fault-injection-cut-point", cut_point]);
    }
    let output = command.output().unwrap();
    assert!(
        !output.status.success(),
        "the process must die at {cut_point}: {}",
        stderr(&output)
    );
}

/// Kills a process at `cut_point` in the middle of a change the comment `text` at `address` stands for.
fn die_during_a_change(project: &BinaryProject, input: &str, cut_point: &str, environment: bool) {
    if cut_point == PARTIAL_MATERIALIZATION {
        // A collaborator comments two elements; the pull changes two files of the tree behind the project's back,
        // and the process that imports them dies between the two.
        let collaborator = project.clone_project();
        comment(&collaborator, input, FIRST_ADDRESS, "first comment");
        comment(&collaborator, input, SECOND_ADDRESS, "second comment");
        let root = collaborator.root().to_string_lossy().into_owned();
        project.git(&["pull", "--quiet", "--ff-only", &root, "HEAD"]);
        run_and_die(project, &["status"], cut_point, environment);
    } else {
        let mut arguments = vec!["comment-address"];
        arguments.extend_from_slice(&element(input, FIRST_ADDRESS));
        arguments.extend_from_slice(&["--text", "first comment"]);
        run_and_die(project, &arguments, cut_point, environment);
    }
}

fn assert_recovered(project: &BinaryProject, input: &str, cut_point: &str) {
    let mut annotations = vec!["annotations"];
    annotations.extend_from_slice(&element(input, FIRST_ADDRESS));
    let read = project.succeed(&annotations);
    assert!(read.contains("first comment"), "{cut_point}: {read}");
    if cut_point == PARTIAL_MATERIALIZATION {
        let mut annotations = vec!["annotations"];
        annotations.extend_from_slice(&element(input, SECOND_ADDRESS));
        let read = project.succeed(&annotations);
        assert!(read.contains("second comment"), "{cut_point}: {read}");
    }
    project.git(&["fsck", "--full", "--strict"]);
    assert_eq!(
        project.git(&["status", "--porcelain"]).trim(),
        "",
        "{cut_point}: the tree must be clean after the recovery"
    );
    let files = project.entity_files();
    assert!(!files.is_empty(), "{cut_point}");
    for file in files {
        let relative = file
            .strip_prefix(project.root())
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let tracked = project.git(&["show", &format!("HEAD:{relative}")]);
        assert_eq!(
            tracked,
            std::fs::read_to_string(&file).unwrap(),
            "{cut_point}: {relative} must be committed as it is in the tree"
        );
    }
}

#[test]
fn a_process_killed_at_each_cut_point_leaves_a_project_the_next_start_recovers() {
    for cut_point in CUT_POINT_NAMES {
        let project = BinaryProject::new();
        let input = project.load_small_image();
        die_during_a_change(&project, &input, cut_point, false);

        assert_recovered(&project, &input, cut_point);
    }
}

#[test]
fn the_cut_point_can_be_named_by_the_environment_variant_of_the_option() {
    let project = BinaryProject::new();
    let input = project.load_small_image();

    die_during_a_change(
        &project,
        &input,
        "journal-committed-before-materialization",
        true,
    );

    assert_recovered(&project, &input, "journal-committed-before-materialization");
}

#[test]
fn a_cut_point_that_does_not_exist_is_refused() {
    let project = BinaryProject::new();

    let output = project.run(&["--fault-injection-cut-point", "no-such-point", "status"]);

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("is no cut point"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_daemon_killed_at_each_cut_point_recovers_before_it_admits_a_client() {
    for cut_point in CUT_POINT_NAMES {
        let project = BinaryProject::new();
        let input = project.load_small_image();

        if cut_point == PARTIAL_MATERIALIZATION {
            // The daemon dies while it opens the project, before it binds its endpoint: no client is admitted.
            let collaborator = project.clone_project();
            comment(&collaborator, &input, FIRST_ADDRESS, "first comment");
            comment(&collaborator, &input, SECOND_ADDRESS, "second comment");
            let root = collaborator.root().to_string_lossy().into_owned();
            project.git(&["pull", "--quiet", "--ff-only", &root, "HEAD"]);
            let daemon = DaemonProcess::abort_before_binding(
                &project,
                &["--fault-injection-cut-point", cut_point],
            );
            assert_eq!(
                daemon.startup_line, "",
                "{cut_point}: the daemon must not start"
            );
        } else {
            let mut daemon =
                DaemonProcess::start(&project, &["--fault-injection-cut-point", cut_point]);
            assert_ne!(daemon.startup_line(), "", "{cut_point}");
            let mut change = vec!["--mode", "client", "comment-address"];
            change.extend_from_slice(&element(&input, FIRST_ADDRESS));
            change.extend_from_slice(&["--text", "first comment"]);
            // The change dies in the daemon at the journal points; the checkpoint dies there at the others.
            let first = project.run(&change);
            let second = project.run(&["--mode", "client", "checkpoint"]);
            assert!(
                !first.status.success() || !second.status.success(),
                "{cut_point}: a call must meet the death of the daemon"
            );
            assert!(daemon.ended_by_itself(), "{cut_point}: the daemon must die");
        }

        // The next daemon recovers before it binds: when it states its startup line the project is whole.
        let daemon = DaemonProcess::start(&project, &[]);
        assert_ne!(
            daemon.startup_line(),
            "",
            "{cut_point}: the next daemon must start"
        );
        let mut annotations = vec!["--mode", "client", "annotations"];
        annotations.extend_from_slice(&element(&input, FIRST_ADDRESS));
        let read = project.succeed(&annotations);
        assert!(read.contains("first comment"), "{cut_point}: {read}");
        project.succeed(&["--mode", "client", "checkpoint"]);
        daemon.kill();
        project.git(&["fsck", "--full", "--strict"]);
        assert_eq!(
            project.git(&["status", "--porcelain"]).trim(),
            "",
            "{cut_point}: the tree must be clean after the recovery"
        );
    }
}
