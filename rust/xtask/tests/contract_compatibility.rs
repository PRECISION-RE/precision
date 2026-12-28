//! The contract gates over a repository laid out like the real one: a workspace directory beside the contract
//! sources, with the registry options and the validation rules copied from the real contract.

#[cfg(test)]
mod contract_gates {
    use std::fs;
    use std::path::{Path, PathBuf};

    use precision_fixtures::RegistrySource;
    use tempfile::TempDir;
    use xtask::{CompatibilityVerdict, ContractCompatibilityGate, ContractError, WorkspaceFiles};

    const FIXTURE_FILE: &str = "precision/fixture/v1/fixture.proto";

    const HEADER: &str = "syntax = \"proto3\";\npackage precision.fixture.v1;\nimport \"buf/validate/validate.proto\";\nimport \"precision/registry/v1/registry.proto\";\n";

    const BASELINE_BODY: &str = r#"
message Request {
  string key = 1 [(buf.validate.field).string.max_len = 8];
  uint32 count = 2;
  reserved 5;
}

message Reply {
  string text = 1 [(precision.registry.v1.text_origin) = TEXT_ORIGIN_PRODUCT];
}

service Svc {
  rpc Get(Request) returns (Reply) {
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "get"
      mcp: MCP_EXPOSURE_TOOL
    };
  }
}
"#;

    /// The repository of the real contract, from the manifest directory of the task runner.
    fn real_contract_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../proto")
    }

    /// The version text the registry options source declares, whatever the release assigned.
    fn declared_version() -> String {
        RegistrySource::new(
            fs::read_to_string(real_contract_root().join("precision/registry/v1/registry.proto"))
                .unwrap(),
        )
        .declared_version()
        .unwrap()
        .to_owned()
    }

    /// A temporary repository: `rust/` for the workspace root and `proto/` for the contract.
    struct Repository {
        directory: TempDir,
    }

    impl Repository {
        /// A repository whose contract holds the registry options, the validation rules and `body` as one fixture.
        fn with_fixture(body: &str) -> Self {
            let directory = tempfile::tempdir().unwrap();
            fs::create_dir_all(directory.path().join("rust")).unwrap();
            let repository = Self { directory };
            for shared in [
                "precision/registry/v1/registry.proto",
                "buf/validate/validate.proto",
            ] {
                let source = fs::read_to_string(real_contract_root().join(shared)).unwrap();
                repository.write_contract_file(shared, &source);
            }
            repository.set_fixture(body);
            repository
        }

        fn set_fixture(&self, body: &str) {
            self.write_contract_file(FIXTURE_FILE, &format!("{HEADER}{body}"));
        }

        fn write_contract_file(&self, name: &str, source: &str) {
            let path = self.directory.path().join("proto").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
        }

        fn files(&self) -> WorkspaceFiles {
            WorkspaceFiles::new(self.directory.path().join("rust"))
        }

        fn baseline_bytes(&self) -> Vec<u8> {
            fs::read(self.files().contract_baseline()).unwrap()
        }
    }

    fn check(repository: &Repository, require_baseline: bool) -> CompatibilityVerdict {
        ContractCompatibilityGate::new(&repository.files())
            .check(require_baseline)
            .unwrap()
    }

    fn released(body: &str) -> Repository {
        let repository = Repository::with_fixture(BASELINE_BODY);
        ContractCompatibilityGate::new(&repository.files())
            .write_baseline(false)
            .unwrap();
        repository.set_fixture(body);
        repository
    }

    #[test]
    fn without_a_baseline_the_check_passes_and_says_that_nothing_was_compared() {
        let repository = Repository::with_fixture(BASELINE_BODY);

        let verdict = check(&repository, false);

        assert!(verdict.passed());
        let text = verdict.to_string();
        assert!(text.contains("no baseline"), "{text}");
        assert!(text.contains("nothing was compared"), "{text}");
        assert!(text.contains("precision-contract.binpb"), "{text}");
    }

    #[test]
    fn without_a_baseline_the_check_fails_when_the_baseline_is_required() {
        let repository = Repository::with_fixture(BASELINE_BODY);

        let verdict = check(&repository, true);

        assert!(!verdict.passed());
        assert!(verdict.to_string().contains("FAILED"));
    }

    #[test]
    fn sources_that_do_not_compile_fail_the_check_even_without_a_baseline() {
        let repository = Repository::with_fixture("this is not protobuf");

        let result = ContractCompatibilityGate::new(&repository.files()).check(false);

        assert!(matches!(result, Err(ContractError::Compile(_))));
    }

    #[test]
    fn the_contract_is_compatible_with_the_baseline_written_from_it() {
        let repository = released(BASELINE_BODY);

        let verdict = check(&repository, true);

        assert!(verdict.passed(), "{verdict}");
    }

    #[test]
    fn writing_the_baseline_twice_yields_the_same_bytes() {
        let repository = Repository::with_fixture(BASELINE_BODY);
        let gate_files = repository.files();
        ContractCompatibilityGate::new(&gate_files)
            .write_baseline(false)
            .unwrap();
        let first = repository.baseline_bytes();

        let written = ContractCompatibilityGate::new(&gate_files)
            .write_baseline(false)
            .unwrap();

        assert_eq!(repository.baseline_bytes(), first);
        assert_eq!(written.bytes(), first.len());
        assert_eq!(written.version(), declared_version());
    }

    #[test]
    fn a_baseline_carries_no_source_comments() {
        let repository = Repository::with_fixture(&format!("// A comment.\n{BASELINE_BODY}"));
        ContractCompatibilityGate::new(&repository.files())
            .write_baseline(false)
            .unwrap();

        let bytes = repository.baseline_bytes();

        assert!(!bytes.windows(10).any(|window| window == b"A comment."));
    }

    #[test]
    fn a_field_added_to_a_message_is_compatible() {
        let repository = released(&BASELINE_BODY.replace(
            "reserved 5;",
            "string note = 3 [(buf.validate.field).string.max_len = 8];\n  reserved 5;",
        ));

        assert!(check(&repository, true).passed());
    }

    #[test]
    fn a_renumbered_field_is_reported_with_its_message_and_numbers() {
        let repository = released(&BASELINE_BODY.replace("uint32 count = 2;", "uint32 count = 3;"));

        let verdict = check(&repository, true);

        assert!(!verdict.passed());
        let text = verdict.to_string();
        assert!(
            text.contains(
                "the field count of precision.fixture.v1.Request changed its number from 2 to 3"
            ),
            "{text}"
        );
    }

    #[test]
    fn a_reused_reserved_number_is_reported() {
        let repository = released(&BASELINE_BODY.replace("reserved 5;", "uint32 extra = 5;"));

        let verdict = check(&repository, true);

        assert!(!verdict.passed());
        let text = verdict.to_string();
        assert!(
            text.contains("which the earlier version reserved"),
            "{text}"
        );
    }

    #[test]
    fn a_changed_effect_class_is_reported_with_the_method() {
        let repository =
            released(&BASELINE_BODY.replace("EFFECT_CLASS_READ", "EFFECT_CLASS_WRITE"));

        let verdict = check(&repository, true);

        assert!(!verdict.passed());
        let text = verdict.to_string();
        assert!(
            text.contains("of the method precision.fixture.v1.Svc.Get changed"),
            "{text}"
        );
    }

    #[test]
    fn a_tightened_rule_is_reported_with_its_field() {
        let repository = released(&BASELINE_BODY.replace("max_len = 8", "max_len = 4"));

        let verdict = check(&repository, true);

        assert!(!verdict.passed());
        let text = verdict.to_string();
        assert!(
            text.contains("of the field key of precision.fixture.v1.Request was tightened"),
            "{text}"
        );
    }

    #[test]
    fn a_loosened_rule_is_compatible() {
        let repository = released(&BASELINE_BODY.replace("max_len = 8", "max_len = 16"));

        assert!(check(&repository, true).passed());
    }

    #[test]
    fn a_baseline_is_not_replaced_by_a_contract_that_breaks_it() {
        let repository = released(&BASELINE_BODY.replace("uint32 count = 2;", "uint32 count = 3;"));
        let before = repository.baseline_bytes();

        let result = ContractCompatibilityGate::new(&repository.files()).write_baseline(false);

        assert!(matches!(
            result,
            Err(ContractError::IncompatibleWithBaseline(_))
        ));
        assert_eq!(repository.baseline_bytes(), before);
    }

    #[test]
    fn a_release_that_declares_its_break_replaces_the_baseline() {
        let repository = released(&BASELINE_BODY.replace("uint32 count = 2;", "uint32 count = 3;"));
        let before = repository.baseline_bytes();

        ContractCompatibilityGate::new(&repository.files())
            .write_baseline(true)
            .unwrap();

        assert_ne!(repository.baseline_bytes(), before);
        assert!(check(&repository, true).passed());
    }

    #[test]
    fn a_contract_that_breaks_a_guardrail_is_refused_as_a_baseline() {
        let repository = Repository::with_fixture(&BASELINE_BODY.replace(
            "string key = 1 [(buf.validate.field).string.max_len = 8];",
            "string key = 1;",
        ));

        let result = ContractCompatibilityGate::new(&repository.files()).write_baseline(false);

        let Err(ContractError::Guardrails(report)) = result else {
            panic!("expected a guardrail refusal");
        };
        assert!(report.to_string().contains("key"), "{report}");
        assert!(!repository.files().contract_baseline().exists());
    }

    #[test]
    fn the_contract_of_the_repository_is_compatible_with_a_baseline_written_from_it() {
        let directory = tempfile::tempdir().unwrap();
        fs::create_dir_all(directory.path().join("rust")).unwrap();
        copy_directory(&real_contract_root(), &directory.path().join("proto"));
        let files = WorkspaceFiles::new(directory.path().join("rust"));
        let gate = ContractCompatibilityGate::new(&files);

        let written = gate.write_baseline(false).unwrap();
        let verdict = gate.check(true).unwrap();

        assert!(written.bytes() > 0);
        assert!(verdict.passed(), "{verdict}");
    }

    fn copy_directory(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.path().is_dir() {
                copy_directory(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }
}
