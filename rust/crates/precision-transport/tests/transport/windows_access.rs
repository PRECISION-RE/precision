//! The access control of the pipe, read back by tools that share no code with Precision.
//!
//! The scripts under `tools` call the Windows security API directly: the owner, the discretionary list and the
//! mandatory label of the pipe are read from the pipe object, on the first instance and on a later one, and compared
//! with the user the system itself reports. The text of the descriptor is never compared, since Windows fills in the
//! primary group and flags the list on its own.
//!
//! The case of a daemon that runs elevated needs an elevated process and the consent of the operator: it is the one
//! ignored test, `elevated_daemon_stays_reachable_by_a_medium_integrity_client`, run with
//! `cargo test -p precision-transport
//! --test transport --locked -- --ignored --exact windows_access::elevated_daemon_stays_reachable_by_a_medium_integrity_client`
//! from an elevated terminal.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tokio::io::{AsyncBufReadExt, BufReader};

use precision_transport::{
    AccountId, DaemonEndpoint, EndpointClient, EndpointDirectory, EndpointRecord,
};

use crate::constants::{ADMINISTRATORS, BROAD_GROUPS, GIVE_UP_AFTER, LOCAL_SYSTEM};
use crate::support::{
    JOURNAL_SEQUENCE, RunningDaemon, endpoint_in, endpoint_transport, journal_sequence,
    record_folder, record_of,
};

/// Start console probes without creating a visible console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Label of medium integrity.
const MEDIUM_INTEGRITY: &str = "S-1-16-8192";

/// Label of low integrity.
const LOW_INTEGRITY: &str = "S-1-16-4096";

/// Label of high integrity, which an elevated process carries.
const HIGH_INTEGRITY: &str = "S-1-16-12288";

/// Security identifier of the Owner Rights group.
const OWNER_RIGHTS: &str = "S-1-3-4";

fn tool(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("transport")
        .join("tools")
        .join(name)
}

fn powershell(arguments: &[&str]) -> String {
    let output = Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
        ])
        .args(arguments)
        .output()
        .expect("Windows PowerShell must be available as the independent reader");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    let errors = String::from_utf8_lossy(&output.stderr);
    if !errors.trim().is_empty() {
        text = format!("{text}\nreader-error={}", errors.replace(['\r', '\n'], " "));
    }
    text
}

fn run_tool(name: &str, arguments: &[&str]) -> String {
    let script = tool(name);
    let mut all = vec!["-File", script.to_str().unwrap()];
    all.extend_from_slice(arguments);
    powershell(&all)
}

/// The user the system reports for this process, read with `whoami`, apart from Precision's own read.
fn user_of_whoami() -> String {
    let output = Command::new("whoami")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["/user", "/fo", "csv", "/nh"])
        .output()
        .expect("whoami must be available");
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .split(',')
        .nth(1)
        .unwrap()
        .trim_matches('"')
        .to_owned()
}

fn acl_of(pipe: &str) -> Vec<String> {
    run_tool("aclreader.ps1", &["-Name", pipe])
        .lines()
        .map(|line| line.trim().to_owned())
        .collect()
}

fn assert_hardened(lines: &[String], user: &str) {
    assert!(
        lines.contains(&format!("owner={user}")),
        "owner is not {user}: {lines:?}"
    );
    assert!(
        lines.contains(&"dacl_protected=True".to_owned()),
        "{lines:?}"
    );
    let dacl: Vec<&String> = lines
        .iter()
        .filter(|line| line.starts_with("dacl_ace"))
        .collect();
    assert_eq!(
        dacl,
        [
            &format!("dacl_ace type=AccessAllowed sid={user} mask=0x0012019F"),
            &format!("dacl_ace type=AccessAllowed sid={OWNER_RIGHTS} mask=0x00020000"),
        ],
        "{lines:?}"
    );
    let label: Vec<&String> = lines
        .iter()
        .filter(|line| line.starts_with("sacl_ace"))
        .collect();
    assert_eq!(
        label,
        [&format!(
            "sacl_ace type=0x11 mask=0x00000001 label_sid={MEDIUM_INTEGRITY}"
        )],
        "{lines:?}"
    );
}

/// The owner and the access rules of `path`, read by a script that shares no code with Precision.
fn directory_acl(path: &Path) -> Vec<String> {
    run_tool("directoryacl.ps1", &["-Path", path.to_str().unwrap()])
        .lines()
        .map(|line| line.trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect()
}

fn assert_private(path: &Path, user: &str) {
    let lines = directory_acl(path);
    let owner = lines
        .iter()
        .find_map(|line| line.strip_prefix("owner="))
        .unwrap_or_else(|| panic!("no owner read for {}: {lines:?}", path.display()));
    assert!(
        owner == user || owner == ADMINISTRATORS,
        "{} is owned by {owner}, not by {user}: {lines:?}",
        path.display()
    );
    let rules: Vec<&String> = lines
        .iter()
        .filter(|line| line.starts_with("ace "))
        .collect();
    assert!(
        !rules.is_empty(),
        "{} has no rule: {lines:?}",
        path.display()
    );
    for rule in rules {
        assert!(rule.contains("type=Allow"), "{rule}");
        let admitted = [user, LOCAL_SYSTEM, ADMINISTRATORS]
            .iter()
            .any(|sid| rule.contains(&format!("sid={sid} ")));
        assert!(
            admitted,
            "{} admits an account beyond the user, the system and the administrators: {rule}",
            path.display()
        );
        for broad in BROAD_GROUPS {
            assert!(
                !rule.contains(&format!("sid={broad} ")),
                "{} admits {broad}: {rule}",
                path.display()
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_private_directory_of_a_project_and_its_record_admit_the_user_and_nobody_else() {
    let project = tempfile::tempdir().unwrap();
    let directory = EndpointDirectory::of_project(project.path()).unwrap();
    let endpoint = DaemonEndpoint::bind(&directory).unwrap();
    let user = user_of_whoami();
    let leaf = directory.path();

    for path in leaf.ancestors().take(3) {
        assert_private(path, &user);
    }
    assert_private(&leaf.join("endpoint.json"), &user);

    drop(endpoint);
    std::fs::remove_dir_all(leaf).unwrap();
}

fn add_foreign_grant(path: &Path) {
    let outcome = run_tool("foreigngrant.ps1", &["-Path", path.to_str().unwrap()]);
    assert_eq!(outcome.trim(), "foreign-grant=added", "{outcome}");
    let lines = directory_acl(path);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("sid=S-1-1-0 ") && line.contains("inherited=False")),
        "{lines:?}"
    );
}

fn assert_user_exclusive(path: &Path, user: &str) {
    let lines = directory_acl(path);
    assert!(lines.contains(&format!("owner={user}")), "{lines:?}");
    assert!(
        lines.contains(&"inheritance_blocked=True".to_owned()),
        "{lines:?}"
    );
    let rules: Vec<_> = lines
        .iter()
        .filter(|line| line.starts_with("ace "))
        .collect();
    assert_eq!(rules.len(), 1, "{lines:?}");
    assert!(rules[0].contains(&format!("sid={user} ")), "{lines:?}");
    assert!(rules[0].contains("rights=FullControl"), "{lines:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_default_private_record_connects_its_account_to_the_daemon() {
    let project = tempfile::tempdir().unwrap();
    let directory = EndpointDirectory::of_project(project.path()).unwrap();
    let daemon = RunningDaemon::start_in(&directory);
    let transport = EndpointClient::connect(&directory).await.unwrap();
    assert_eq!(journal_sequence(transport).await, Some(JOURNAL_SEQUENCE));
    daemon.stop().await;
    std::fs::remove_dir_all(directory.path()).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_insecure_reused_directory_is_refused_before_publication() {
    let project = tempfile::tempdir().unwrap();
    let directory = EndpointDirectory::of_project(project.path()).unwrap();
    directory.prepare().unwrap();
    add_foreign_grant(directory.path());

    let refusal = DaemonEndpoint::bind(&directory);
    assert!(
        matches!(
            refusal,
            Err(precision_transport::TransportError::SecurityAccessMismatch { .. })
        ),
        "{refusal:?}"
    );
    assert!(!directory.path().join("endpoint.json").exists());
    std::fs::remove_dir_all(directory.path()).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_secure_reused_directory_publishes_an_exclusive_record() {
    let project = tempfile::tempdir().unwrap();
    let directory = EndpointDirectory::of_project(project.path()).unwrap();
    let first = DaemonEndpoint::bind(&directory).unwrap();
    drop(first);
    let fixed_temporary = directory.path().join("endpoint.json.tmp");
    std::fs::write(&fixed_temporary, b"untrusted precreated file").unwrap();
    add_foreign_grant(&fixed_temporary);

    let endpoint = DaemonEndpoint::bind(&directory).unwrap();
    let user = user_of_whoami();
    assert_user_exclusive(directory.path(), &user);
    assert_user_exclusive(&directory.path().join("endpoint.json"), &user);
    assert_eq!(
        std::fs::read(&fixed_temporary).unwrap(),
        b"untrusted precreated file"
    );
    drop(endpoint);
    std::fs::remove_dir_all(directory.path()).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_refuses_foreign_directory_and_record_access() {
    for (grant_on_record, in_chosen_folder) in
        [(false, false), (true, false), (false, true), (true, true)]
    {
        let project = tempfile::tempdir().unwrap();
        let chosen = tempfile::tempdir().unwrap();
        let directory = if in_chosen_folder {
            EndpointDirectory::chosen(chosen.path(), project.path())
        } else {
            EndpointDirectory::of_project(project.path())
        }
        .unwrap();
        let endpoint = DaemonEndpoint::bind(&directory).unwrap();
        let granted = if grant_on_record {
            directory.path().join("endpoint.json")
        } else {
            directory.path().to_path_buf()
        };
        add_foreign_grant(&granted);
        let refusal = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            EndpointClient::connect(&directory),
        )
        .await
        .unwrap();
        assert!(
            matches!(
                refusal,
                Err(precision_transport::TransportError::SecurityAccessMismatch { .. })
            ),
            "{refusal:?}"
        );
        drop(endpoint);
        std::fs::remove_dir_all(directory.path()).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chosen_folder_open_to_others_holds_a_folder_of_the_user_alone_and_keeps_its_list() {
    let parent = tempfile::tempdir().unwrap();
    let chosen = parent.path().join("chosen");
    std::fs::create_dir(&chosen).unwrap();
    add_foreign_grant(&chosen);
    let project = tempfile::tempdir().unwrap();
    let directory = EndpointDirectory::chosen(&chosen, project.path()).unwrap();
    let lists = || [directory_acl(parent.path()), directory_acl(&chosen)];
    let before = lists();

    let daemon = RunningDaemon::start_in(&directory);
    let transport = EndpointClient::connect(&directory).await.unwrap();
    assert_eq!(journal_sequence(transport).await, Some(JOURNAL_SEQUENCE));

    let user = user_of_whoami();
    assert_user_exclusive(directory.path(), &user);
    assert_user_exclusive(&directory.path().join("endpoint.json"), &user);
    daemon.stop().await;
    assert_eq!(lists(), before);
}

/// Changes the access list of `path` with `icacls`, which shares no code with Precision.
fn icacls(path: &Path, arguments: &[&str]) {
    let changed = Command::new("icacls")
        .creation_flags(CREATE_NO_WINDOW)
        .arg(path)
        .args(arguments)
        .output()
        .expect("icacls must be available");
    assert!(changed.status.success(), "{changed:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_opened_to_others_and_one_this_account_cannot_open_are_told_apart() {
    let chosen = tempfile::tempdir().unwrap();
    let directory = EndpointDirectory::chosen(chosen.path(), chosen.path()).unwrap();
    let daemon = RunningDaemon::start_in(&directory);
    let record = directory.path().join("endpoint.json");
    let user = user_of_whoami();

    add_foreign_grant(&record);
    let opened = EndpointClient::connect(&directory).await.unwrap_err();
    icacls(
        &record,
        &[
            "/inheritance:r",
            "/remove:g",
            "*S-1-1-0",
            "/remove:g",
            &format!("*{user}"),
            "/grant:r",
            "*S-1-5-18:F",
        ],
    );
    let closed = EndpointClient::connect(&directory).await.unwrap_err();
    icacls(&record, &["/grant:r", &format!("*{user}:F")]);
    daemon.stop().await;

    assert!(
        matches!(
            opened,
            precision_transport::TransportError::SecurityAccessMismatch { .. }
        ),
        "{opened:?}"
    );
    assert!(
        matches!(
            closed,
            precision_transport::TransportError::LockHeldByAnotherAccount
        ),
        "{closed:?}"
    );
    assert_ne!(opened.to_string(), closed.to_string());
}

/// Such is the ordinary list of a data disk: its folders may be modified, and their owner cannot be set.
#[tokio::test(flavor = "multi_thread")]
async fn a_chosen_folder_the_account_may_modify_and_not_control_serves() {
    let parent = tempfile::tempdir().unwrap();
    let chosen = parent.path().join("chosen");
    std::fs::create_dir(&chosen).unwrap();
    let user = user_of_whoami();
    icacls(
        &chosen,
        &["/inheritance:r", "/grant:r", &format!("*{user}:(OI)(CI)M")],
    );
    let project = tempfile::tempdir().unwrap();
    let directory = EndpointDirectory::chosen(&chosen, project.path()).unwrap();
    let before = directory_acl(&chosen);

    for _run in ["first", "second"] {
        let daemon = RunningDaemon::start_in(&directory);
        let transport = EndpointClient::connect(&directory).await.unwrap();
        assert_eq!(journal_sequence(transport).await, Some(JOURNAL_SEQUENCE));
        assert_user_exclusive(directory.path(), &user);
        daemon.stop().await;
    }
    assert_eq!(directory_acl(&chosen), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn retained_directory_security_authority_cannot_replace_a_serving_record() {
    use precision_transport::constants::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    use std::os::windows::fs::OpenOptionsExt;
    use windows_permissions::constants::{AccessRights, SeObjectType, SecurityInformation};
    use windows_permissions::wrappers::{GetSecurityInfo, SetSecurityInfo};
    let project = tempfile::tempdir().unwrap();
    let directory = EndpointDirectory::of_project(project.path()).unwrap();
    directory.prepare().unwrap();
    let mut retained = std::fs::OpenOptions::new()
        .access_mode((AccessRights::ReadControl | AccessRights::WriteDac).bits())
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(directory.path())
        .unwrap();
    let original = GetSecurityInfo(
        &retained,
        SeObjectType::SE_FILE_OBJECT,
        SecurityInformation::Dacl,
    )
    .unwrap();
    add_foreign_grant(directory.path());
    SetSecurityInfo(
        &mut retained,
        SeObjectType::SE_FILE_OBJECT,
        SecurityInformation::Dacl | SecurityInformation::ProtectedDacl,
        None,
        None,
        original.dacl(),
        None,
    )
    .unwrap();
    let endpoint = DaemonEndpoint::bind(&directory).unwrap();
    add_foreign_grant(directory.path());
    let record = directory.path().join("endpoint.json");
    let alternate = directory.path().join("compromised.json");
    std::fs::write(&alternate, b"compromised identity").unwrap();
    assert!(std::fs::remove_file(&record).is_err());
    assert!(std::fs::rename(&record, directory.path().join("displaced.json")).is_err());
    assert!(std::fs::rename(&alternate, &record).is_err());
    assert_eq!(
        precision_transport::EndpointRecord::read(directory.path()).unwrap(),
        *endpoint.record()
    );
    drop(endpoint);
    std::fs::rename(&alternate, &record).unwrap();
    SetSecurityInfo(
        &mut retained,
        SeObjectType::SE_FILE_OBJECT,
        SecurityInformation::Dacl | SecurityInformation::ProtectedDacl,
        None,
        None,
        original.dacl(),
        None,
    )
    .unwrap();
    drop(retained);
    let restarted = DaemonEndpoint::bind(&directory).unwrap();
    drop(restarted);
    std::fs::remove_dir_all(directory.path()).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_serving_daemon_pins_its_private_directory_against_replacement() {
    let project = tempfile::tempdir().unwrap();
    let directory = EndpointDirectory::of_project(project.path()).unwrap();
    let endpoint = DaemonEndpoint::bind(&directory).unwrap();
    let replacement = directory.path().with_extension("moved");
    assert!(std::fs::rename(directory.path(), &replacement).is_err());
    drop(endpoint);
    std::fs::rename(directory.path(), &replacement).unwrap();
    std::fs::remove_dir_all(replacement).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_instance_has_the_owner_the_protected_list_and_the_label_the_decision_records() {
    let directory = tempfile::tempdir().unwrap();
    let endpoint = DaemonEndpoint::bind(&endpoint_in(directory.path())).unwrap();
    let user = user_of_whoami();

    let lines = acl_of(endpoint.record().name().as_str());

    assert_hardened(&lines, &user);
    assert_eq!(endpoint.record().account().as_str(), user);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_later_instance_has_the_same_access_control() {
    let directory = tempfile::tempdir().unwrap();
    let daemon = RunningDaemon::start(directory.path());
    let record = EndpointRecord::read(endpoint_in(directory.path()).path()).unwrap();
    // A call makes the listener accept, which creates a later instance of the pipe.
    assert_eq!(
        journal_sequence(endpoint_transport(directory.path()).await).await,
        Some(JOURNAL_SEQUENCE)
    );
    let user = user_of_whoami();

    let lines = acl_of(record.name().as_str());

    assert_hardened(&lines, &user);
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_cannot_change_the_descriptor_or_delete_the_pipe() {
    let directory = tempfile::tempdir().unwrap();
    let daemon = RunningDaemon::start(directory.path());
    let record = EndpointRecord::read(endpoint_in(directory.path()).path()).unwrap();

    let probes = run_tool("accessprobe.ps1", &["-Name", record.name().as_str()]);
    daemon.stop().await;

    let outcome = |right: &str| -> String {
        probes
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix(&format!("{right}="))
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| panic!("no result for {right} in {probes:?}"))
    };
    assert_eq!(outcome("READ_CONTROL"), "0");
    assert_eq!(outcome("CLIENT_RIGHTS"), "0");
    for refused in ["WRITE_DAC", "WRITE_OWNER", "DELETE", "GENERIC_ALL"] {
        assert_eq!(outcome(refused), "5", "{refused}");
    }
}

/// Outcome code and exception from a pipe client at integrity level `level`.
///
/// The client writes its outcome in a disposable directory labeled low integrity.
fn client_outcome(pipe: &str, level: &str) -> (String, String) {
    let results = tempfile::tempdir().unwrap();
    let prepared = run_tool(
        "labelrights.ps1",
        &["-Path", results.path().to_str().unwrap()],
    );
    assert_eq!(prepared.trim(), "label-rights=granted");
    let labeled = Command::new("icacls")
        .creation_flags(CREATE_NO_WINDOW)
        .arg(results.path())
        .args(["/setintegritylevel", "(OI)(CI)L"])
        .output()
        .expect("icacls must be available");
    assert!(labeled.status.success(), "{labeled:?}");
    let result_file = results.path().join("result.txt");
    let client = tool("pipeclient.ps1");
    let command = format!(
        "powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\" -Name {pipe} -ResultFile \"{}\"",
        client.display(),
        result_file.display()
    );
    let launched = Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(tool("launcher.ps1"))
        .args(["-CommandLine", &command, "-IntegritySid", level])
        .output()
        .expect("the restricted launcher must execute");
    let native_exit = checked_launcher_exit(&launched);
    let written = std::fs::read_to_string(&result_file).unwrap_or_else(|error| {
        panic!("the client left no result ({error}); launcher: {launched:?}")
    });
    let (code_line, detail) = written.split_once('\n').unwrap_or((&written, ""));
    let reported_code = code_line.trim().trim_start_matches("code=");
    assert_eq!(
        reported_code.parse::<u32>().unwrap(),
        native_exit,
        "{launched:?}"
    );
    (
        code_line.trim().trim_start_matches("code=").to_owned(),
        detail.trim().to_owned(),
    )
}

/// Validates native completion and cleanup before any result-file consumption.
fn checked_launcher_exit(output: &std::process::Output) -> u32 {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let diagnostic: serde_json::Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|error| panic!("invalid launcher diagnostic: {error}; {output:?}"));
    assert_eq!(diagnostic["stage"], "ChildExited", "{output:?}");
    assert_eq!(diagnostic["native_error"], 0, "{output:?}");
    assert_eq!(diagnostic["child_completed"], true, "{output:?}");
    assert!(
        diagnostic["process_id"].as_u64().is_some_and(|id| id > 0),
        "{output:?}"
    );
    assert_eq!(
        diagnostic["cleanup_failures"],
        serde_json::json!([]),
        "{output:?}"
    );
    assert!(stderr.trim().is_empty(), "{output:?}");
    let child_exit = u32::try_from(diagnostic["child_exit"].as_u64().unwrap()).unwrap();
    assert_eq!(
        output.status.code().map(i32::cast_unsigned),
        Some(child_exit),
        "{output:?}"
    );
    child_exit
}

#[test]
fn completed_refused_child_preserves_its_native_exit() {
    use std::os::windows::process::ExitStatusExt;
    let output = std::process::Output {
        status: std::process::ExitStatus::from_raw(5),
        stdout: br#"{"stage":"ChildExited","native_error":0,"process_id":1,"child_exit":5,"child_completed":true,"cleanup_failures":[]}"#.to_vec(),
        stderr: Vec::new(),
    };
    assert_eq!(checked_launcher_exit(&output), 5);
}

#[test]
fn completed_child_preserves_high_bit_native_exit() {
    use std::os::windows::process::ExitStatusExt;
    let output = std::process::Output {
        status: std::process::ExitStatus::from_raw(0xc000_0142),
        stdout: br#"{"stage":"ChildExited","native_error":0,"process_id":1,"child_exit":3221225794,"child_completed":true,"cleanup_failures":[]}"#.to_vec(),
        stderr: Vec::new(),
    };
    assert_eq!(checked_launcher_exit(&output), 0xc000_0142);
}

#[test]
fn wrapper_failure_cannot_be_hidden_by_a_successful_child_diagnostic() {
    use std::os::windows::process::ExitStatusExt;
    let output = std::process::Output {
        status: std::process::ExitStatus::from_raw(1),
        stdout: br#"{"stage":"ChildExited","native_error":0,"process_id":1,"child_exit":0,"child_completed":true,"cleanup_failures":[]}"#.to_vec(),
        stderr: Vec::new(),
    };
    assert!(std::panic::catch_unwind(|| checked_launcher_exit(&output)).is_err());
}

#[test]
fn cleanup_failure_refuses_result_file_consumption() {
    use std::os::windows::process::ExitStatusExt;
    let output = std::process::Output {
        status: std::process::ExitStatus::from_raw(0),
        stdout: br#"{"stage":"ChildExited","native_error":0,"process_id":1,"child_exit":0,"child_completed":true,"cleanup_failures":[{"stage":"CloseProcess","native_error":6}]}"#.to_vec(),
        stderr: Vec::new(),
    };
    assert!(std::panic::catch_unwind(|| checked_launcher_exit(&output)).is_err());
}

#[test]
fn invalid_integrity_sid_reports_acquisition_failure_without_a_child() {
    let output = Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(tool("launcher.ps1"))
        .args([
            "-CommandLine",
            "unused because SID conversion fails",
            "-IntegritySid",
            "invalid-sid",
        ])
        .output()
        .unwrap();
    let diagnostic: serde_json::Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}; {output:?}"));
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(diagnostic["stage"], "ConvertSid", "{output:?}");
    assert!(
        diagnostic["native_error"]
            .as_i64()
            .is_some_and(|code| code != 0),
        "{output:?}"
    );
    assert_eq!(diagnostic["process_id"], 0, "{output:?}");
    assert_eq!(diagnostic["child_completed"], false, "{output:?}");
    assert!(diagnostic["child_exit"].is_null(), "{output:?}");
    assert_eq!(
        diagnostic["cleanup_failures"],
        serde_json::json!([]),
        "{output:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_of_medium_integrity_is_admitted_and_one_of_low_integrity_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let daemon = RunningDaemon::start(directory.path());
    let record = EndpointRecord::read(endpoint_in(directory.path()).path()).unwrap();

    let assertions = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let medium = client_outcome(record.name().as_str(), MEDIUM_INTEGRITY);
        let low = client_outcome(record.name().as_str(), LOW_INTEGRITY);

        assert_eq!(
            medium.0, "0",
            "a medium-integrity client of the same user must connect: {medium:?}"
        );
        assert_eq!(
            low.0, "5",
            "a low-integrity client must be refused with access denied: {low:?}"
        );
    }));
    daemon.stop().await;
    if let Err(panic) = assertions {
        std::panic::resume_unwind(panic);
    }
}

/// Run from an elevated terminal with the operator's consent: a daemon that runs elevated stays reachable by the
/// unelevated command line of the same user, and still refuses a process of low integrity.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an elevated process and the consent of the operator"]
async fn elevated_daemon_stays_reachable_by_a_medium_integrity_client() {
    let groups = Command::new("whoami")
        .creation_flags(CREATE_NO_WINDOW)
        .arg("/groups")
        .output()
        .expect("whoami must be available");
    assert!(
        String::from_utf8_lossy(&groups.stdout).contains(HIGH_INTEGRITY),
        "this test must run in an elevated process: its token does not carry {HIGH_INTEGRITY}"
    );
    // The elevated daemon creates its endpoint in the user's default private location.
    // A client at medium integrity under the same account must still read its record.
    let project = tempfile::tempdir().unwrap();
    let directory = EndpointDirectory::of_project(project.path()).unwrap();
    let daemon = RunningDaemon::start_in(&directory);
    let record = precision_transport::EndpointRecord::read(directory.path()).unwrap();
    let user = user_of_whoami();

    let lines = acl_of(record.name().as_str());
    let medium = client_outcome(record.name().as_str(), MEDIUM_INTEGRITY);
    let low = client_outcome(record.name().as_str(), LOW_INTEGRITY);
    let connected = EndpointClient::connect(&directory).await;

    assert_private(directory.path(), &user);
    assert_hardened(&lines, &user);
    assert_eq!(
        medium.0, "0",
        "the unelevated client of the same user must connect: {medium:?}"
    );
    assert_eq!(low.0, "5", "{low:?}");
    assert!(connected.is_ok(), "{:?}", connected.err());
    daemon.stop().await;
    std::fs::remove_dir_all(directory.path()).unwrap();
}

/// A program that takes the name of an endpoint learns how far it may act as the client that reaches it.
#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_on_the_pipe_cannot_act_as_the_client_that_reaches_it() {
    let directory = tempfile::tempdir().unwrap();
    let record = record_of(
        &endpoint_in(directory.path()),
        AccountId::current().unwrap(),
    );
    record.publish(&record_folder(directory.path())).unwrap();
    let mut stranger = tokio::process::Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .args(["-NoProfile", "-NonInteractive"])
        .arg("-File")
        .arg(tool("impersonation.ps1"))
        .args(["-Name", record.name().as_str()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Windows PowerShell must be available as the foreign server");
    let mut report = BufReader::new(stranger.stdout.take().unwrap()).lines();
    let listening = tokio::time::timeout(GIVE_UP_AFTER, report.next_line())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(listening.as_deref(), Some("listening"), "{stranger:?}");

    let refused = EndpointClient::connect(&endpoint_in(directory.path())).await;

    let level = tokio::time::timeout(GIVE_UP_AFTER, report.next_line())
        .await
        .unwrap()
        .unwrap();
    let output = tokio::time::timeout(GIVE_UP_AFTER, stranger.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(
        level.as_deref(),
        Some("level=Anonymous"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
