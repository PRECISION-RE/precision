//! Runs a test where git reads no configuration of the machine.
//!
//! The connector and git read the configuration the environment names, and a process cannot change its environment
//! while its tests run. Each test therefore runs again, alone, in a process started with an empty configuration.

use std::env;
use std::fs;
use std::process::Command;

/// Set in the process that runs one test where no configuration of the machine is read.
const ISOLATED: &str = "CONNECTOR_TEST_ISOLATED";

/// Whether this process reads no git configuration of the machine.
pub(crate) fn isolated() -> bool {
    env::var_os(ISOLATED).is_some()
}

/// Runs the calling test alone in an isolated process and says that it did, so that the caller has nothing left to do.
/// In that process it says that nothing ran, and the caller goes on.
pub(crate) fn ran_elsewhere() -> bool {
    if isolated() {
        return false;
    }
    let current = std::thread::current();
    let test = current
        .name()
        .expect("the harness names the thread of a test after it");
    // git reads its ignore and attribute files below the home folder whatever names its configuration.
    let home = tempfile::tempdir().unwrap();
    let configuration = home.path().join("gitconfig");
    fs::write(&configuration, "").unwrap();
    let output = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            test,
            "--include-ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(ISOLATED, "1")
        .env("GIT_CONFIG_GLOBAL", &configuration)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stdout);
    // The harness of the caller shows what the isolated run wrote when the test fails.
    print!("{report}{}", String::from_utf8_lossy(&output.stderr));
    assert!(
        output.status.success() && report.contains("test result: ok. 1 passed"),
        "{test} failed in its isolated process"
    );
    true
}
