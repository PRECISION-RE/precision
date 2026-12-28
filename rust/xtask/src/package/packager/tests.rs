use super::*;

#[test]
fn entropy_failure_cannot_issue_an_instance() {
    let failed = issue_instance(|bytes| {
        bytes.fill(0x11);
        Err(getrandom::Error::UNSUPPORTED)
    });
    assert!(matches!(failed, Err(PackageError::Entropy(_))));
    assert_eq!(
        issue_instance(|bytes| {
            bytes.fill(0x42);
            Ok(())
        })
        .unwrap(),
        BuildInstance::from_random_bytes([0x42; BUILD_INSTANCE_BYTES])
    );
}

#[test]
fn native_target_is_qualified_without_a_cross_target_fallback() {
    let native = native_target().unwrap();
    assert!(matches!(native.as_str(), WINDOWS_TARGET | LINUX_TARGET));
}

#[test]
fn cross_target_refusal_precedes_artifact_production() {
    let native = native_target().unwrap();
    let requested = BuildTarget::new(if native.as_str() == WINDOWS_TARGET {
        LINUX_TARGET
    } else {
        WINDOWS_TARGET
    })
    .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let output = directory.path().join("unpublished");
    let profile = super::super::ProfileName::new(super::super::constants::DEFAULT_PROFILE).unwrap();
    let failure = package(
        &WorkspaceFiles::new(directory.path()),
        &CargoRunner::from_environment(),
        PackageRequest::builder()
            .output(&output)
            .target(&requested)
            .profile(&profile)
            .features(&[])
            .no_default_features(false)
            .build(),
    )
    .unwrap_err();
    assert!(
        matches!(failure, PackageError::CrossTarget { requested: actual, native: actual_native }
        if actual == requested && actual_native == native)
    );
    assert!(!output.exists());
}

#[test]
fn staged_digest_covers_the_final_bytes() {
    let directory = tempfile::tempdir().unwrap();
    let artifact = directory.path().join("artifact");
    fs::write(&artifact, b"first final artifact").unwrap();
    let first = content_identity(&artifact).unwrap();
    fs::write(&artifact, b"second final artifact").unwrap();
    assert_ne!(first, content_identity(&artifact).unwrap());
    assert!(matches!(
        canonical(&directory.path().join("absent")),
        Err(PackageError::Io { .. })
    ));
}

#[test]
fn failed_finalization_preserves_its_path_and_native_source() {
    use std::error::Error;
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("absent-artifact");
    let destination = directory.path().join("private-stage");
    let identity = BuildIdentity::from_compiled("", WINDOWS_TARGET).unwrap();
    let failure = finalize_copy(&source, &destination, &identity).unwrap_err();
    assert!(matches!(&failure, PackageError::Io { path, .. } if path == &destination));
    assert!(failure.source().unwrap().is::<std::io::Error>());
    assert!(!destination.exists());
}

#[test]
fn failed_native_compiler_retains_malformed_stdout_status_and_parse_cause() {
    use std::error::Error;
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("compiler_fixture.rs");
    let executable = directory.path().join(if cfg!(windows) {
        "compiler_fixture.exe"
    } else {
        "compiler_fixture"
    });
    fs::write(
        &source,
        "fn main() { println!(\"not json\"); std::process::exit(101); }",
    )
    .unwrap();
    let fixture_build = Command::new("rustc")
        .arg(&source)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        fixture_build.status.success(),
        "{}",
        String::from_utf8_lossy(&fixture_build.stderr)
    );
    let files = WorkspaceFiles::new(directory.path());
    let runner = CargoRunner::with_program(&executable);
    let target = native_target().unwrap();
    let profile = super::super::ProfileName::new(super::super::constants::DEFAULT_PROFILE).unwrap();
    let output = directory.path().join("unpublished");
    let request = PackageRequest::builder()
        .output(&output)
        .profile(&profile)
        .features(&[])
        .no_default_features(false)
        .build();
    let recipe: Recipe = serde_json::from_value(
        serde_json::json!({"package":"fixture", "binary":"fixture", "manifest":"Cargo.toml"}),
    )
    .unwrap();
    let failure = Compilation::builder()
        .files(&files)
        .runner(&runner)
        .request(request)
        .target(&target)
        .instance(BuildInstance::from_random_bytes(
            [0x42; BUILD_INSTANCE_BYTES],
        ))
        .target_directory(directory.path())
        .build_directory(directory.path())
        .build()
        .compile(&recipe, &files.manifest())
        .unwrap_err();
    match &failure {
        PackageError::CompilerExit {
            status,
            stdout,
            message_error,
        } => {
            assert_eq!(status.code(), Some(101));
            assert_eq!(stdout, b"not json\n");
            assert!(message_error.as_ref().unwrap().is_syntax());
            assert!(failure.source().unwrap().is::<serde_json::Error>());
            eprintln!(
                "compiler failure fixture: executable={}, status={status}, stdout_bytes={}",
                executable.display(),
                stdout.len()
            );
        }
        other => panic!("unexpected compiler failure: {other:?}"),
    }
    assert!(!output.try_exists().unwrap());
}
