use std::path::{Path, PathBuf};
use std::process::Command;

use precision_build_provenance::constants::BUILD_IDENTITY_COMMAND;
use precision_build_provenance::{BuildIdentity, BuildProvenance};
use precision_project_format::decode_record;

use super::stderr;

pub(crate) fn supplied_executable(variable: &str) -> PathBuf {
    let path =
        PathBuf::from(std::env::var_os(variable).expect("the qualification names its artifact"));
    assert!(path.is_file(), "{}", path.display());
    path
}

pub(crate) fn identity(executable: &Path, directory: &Path) -> BuildIdentity {
    let output = Command::new(executable)
        .current_dir(directory)
        .arg("--project")
        .arg(directory.join("missing-project"))
        .arg("--config-file")
        .arg(directory.join("missing-configuration.toml"))
        .arg(BUILD_IDENTITY_COMMAND)
        .env(
            "PRECISION_PACKAGE_BUILD_INSTANCE",
            "runtime-value-is-not-provenance",
        )
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    decode_record(&output.stdout).unwrap()
}

/// Two distinct packaged builds of the same version, checked through their own command lines.
pub(crate) fn supplied_builds(directory: &Path) -> [(PathBuf, BuildIdentity); 2] {
    let pair = ["PACKAGED_PRECISION_EXE", "ALTERNATE_PRECISION_EXE"].map(|variable| {
        let path = supplied_executable(variable);
        let build = identity(&path, directory);
        assert!(matches!(build.provenance, BuildProvenance::Complete(_)));
        (path, build)
    });
    let [(first, first_identity), (second, second_identity)] = &pair;
    assert_ne!(first_identity, second_identity);
    assert_eq!(version(first), version(second));
    pair
}

fn version(executable: &Path) -> Vec<u8> {
    let output = Command::new(executable).arg("--version").output().unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert_ne!(output.stdout.as_slice(), b"");
    output.stdout
}
