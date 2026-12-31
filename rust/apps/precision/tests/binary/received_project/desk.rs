//! A folder where a test plays the author of a project and the user who receives it.
//! Every git command and every run of the binary reads a git configuration of this folder alone.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, small_image};

/// Characters a line of the terminal may hold: the bound of the product and the words around it.
const LONGEST_LINE: usize = 4200;

pub(super) struct Desk {
    folder: tempfile::TempDir,
}

/// A directory the binary and git run on.
pub(super) struct Project<'desk> {
    desk: &'desk Desk,
    root: PathBuf,
    endpoints: tempfile::TempDir,
}

impl Desk {
    pub(super) fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::write(
            folder.path().join("gitconfig"),
            "[user]\n\tname = Test Person\n\temail = test@example.test\n[commit]\n\tgpgsign = false\n\
             [core]\n\tautocrlf = false\n\tlongpaths = true\n[init]\n\tdefaultBranch = main\n",
        )
        .unwrap();
        fs::write(folder.path().join("configuration.toml"), "").unwrap();
        Self { folder }
    }

    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// The small image, outside every project.
    pub(super) fn image(&self) -> String {
        let path = self.path("small.exe");
        fs::write(&path, small_image()).unwrap();
        path.to_str().unwrap().to_owned()
    }

    pub(super) fn at(&self, root: PathBuf) -> Project<'_> {
        let builder = &mut tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        Project {
            desk: self,
            root,
            endpoints: builder.tempdir().unwrap(),
        }
    }

    /// A project that the binary initialised.
    pub(super) fn project(&self, name: &str) -> Project<'_> {
        let project = self.at(self.path(name));
        project.succeed(&["init"]);
        project.identify();
        project
    }

    /// A clone of `source`, with the links of its tree made as links.
    pub(super) fn clone_of(&self, source: &Project<'_>, name: &str) -> Project<'_> {
        let root = self.path(name);
        let output = self
            .git_command(self.folder.path())
            .args([
                "-c",
                "core.symlinks=true",
                "clone",
                "-q",
                "-c",
                "core.symlinks=true",
            ])
            .arg(&source.root)
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let project = self.at(root);
        project.identify();
        project
    }

    fn git_command(&self, folder: &Path) -> Command {
        let mut command = Command::new("git");
        command
            .current_dir(folder)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.path("gitconfig"));
        command
    }
}

impl Project<'_> {
    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_precision"));
        command.env_clear();
        for variable in [
            "SystemRoot",
            "PATH",
            "TEMP",
            "TMP",
            "TMPDIR",
            "HOME",
            "USERPROFILE",
            "XDG_RUNTIME_DIR",
            "XDG_DATA_HOME",
        ] {
            if let Some(value) = std::env::var_os(variable) {
                command.env(variable, value);
            }
        }
        command
            .env("PRECISION_ENDPOINT_DIRECTORY", self.endpoints.path())
            .env(
                "PRECISION_CONFIG_FILE",
                self.desk.path("configuration.toml"),
            )
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.desk.path("gitconfig"))
            .arg("--project")
            .arg(&self.root)
            .args(arguments);
        command
    }

    pub(super) fn run(&self, arguments: &[&str]) -> Output {
        self.command(arguments).output().unwrap()
    }

    pub(super) fn succeed(&self, arguments: &[&str]) -> String {
        let output = self.run(arguments);
        assert!(
            output.status.success(),
            "{arguments:?} on {} failed: {}",
            self.root.display(),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    /// What the binary said of a command it refused.
    pub(super) fn refused(&self, arguments: &[&str]) -> String {
        let output = self.run(arguments);
        assert!(
            !output.status.success(),
            "{arguments:?} on {} succeeded: {}",
            self.root.display(),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stderr).unwrap()
    }

    pub(super) fn git(&self, arguments: &[&str]) -> String {
        let output = self
            .desk
            .git_command(&self.root)
            .args(arguments)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {arguments:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    /// An identity of its own for the repository, which the checkpoints are made under.
    pub(super) fn identify(&self) {
        self.git(&["config", "user.name", "Test Person"]);
        self.git(&["config", "user.email", "test@example.test"]);
        self.git(&["config", "commit.gpgsign", "false"]);
    }

    pub(super) fn commit_all(&self, subject: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", subject]);
    }

    pub(super) fn entity_file(&self) -> PathBuf {
        let mut files = BTreeMap::new();
        collect(&self.root.join("precision/entities"), &mut files);
        files
            .into_keys()
            .next()
            .expect("the project names an entry")
    }

    /// Loads `image` and names its first instruction, which writes an entity file and a checkpoint.
    pub(super) fn name_entry(&self, image: &str, name: &str) {
        let loaded: serde_json::Value =
            serde_json::from_str(&self.succeed(&["load", "--path", image])).unwrap();
        let address = format!("{SMALL_IMAGE_TEXT_ADDRESS:#x}");
        self.succeed(&[
            "rename-function",
            "--element-input",
            loaded["input"].as_str().unwrap(),
            "--element-stage",
            "runtime-image",
            "--element-address",
            &address,
            "--new-name",
            name,
        ]);
    }
}

/// Every line is text to read and of a bounded length, and no line is one a record wrote.
pub(super) fn shown_safely(said: &str) {
    for line in said.lines() {
        assert!(
            !line
                .chars()
                .any(|character| character.is_control() || character == '\u{202e}'),
            "{line:?}"
        );
        assert!(
            line.chars().count() <= LONGEST_LINE,
            "{} characters",
            line.chars().count()
        );
        assert!(
            !line.starts_with("warning: the project is verified"),
            "{line}"
        );
    }
}

fn collect(directory: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, files);
        } else {
            let bytes = fs::read(&path).unwrap();
            files.insert(path, bytes);
        }
    }
}
