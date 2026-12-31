//! The rights of a file, set and read through the program the system ships for it.

use std::path::Path;
use std::process::Command;

/// Runs `icacls` on `path` and returns what it prints.
///
/// Windows offers no way to edit rights to a program without unsafe code.
pub(super) fn icacls(path: &Path, arguments: &[&str]) -> String {
    let output = Command::new("icacls")
        .arg(path)
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}
