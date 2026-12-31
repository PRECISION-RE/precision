//! A project the binary initialised, and the processes the tests run on it.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, small_image};

#[cfg(feature = "mcp")]
mod image_element;
#[cfg(feature = "mcp")]
mod json_number;
#[cfg(feature = "mcp")]
mod mcp_content;
#[cfg(feature = "mcp")]
mod mcp_pages;
#[cfg(feature = "mcp")]
mod mcp_session;
mod production_executable;

#[cfg(feature = "mcp")]
pub(crate) use image_element::element;
#[cfg(feature = "mcp")]
pub(crate) use json_number::number;
#[cfg(feature = "mcp")]
pub(crate) use mcp_content::{text_of, unmarked};
#[cfg(feature = "mcp")]
pub(crate) use mcp_pages::tool_pages;
#[cfg(feature = "mcp")]
pub(crate) use mcp_session::McpSession;
pub(crate) use production_executable::{identity, supplied_builds, supplied_executable};

#[cfg(feature = "fault-injection")]
mod daemon_abort;
mod endpoint_directory_cleanup;

#[cfg(feature = "fault-injection")]
use daemon_abort::DaemonAbort;
pub(crate) use endpoint_directory_cleanup::EndpointDirectoryCleanup;

/// How often a bounded run looks whether its process has ended.
const EXIT_POLL: Duration = Duration::from_millis(20);

/// The address of the first byte of the code of the small image, as a command line states it.
pub(crate) fn text_address() -> String {
    format!("{SMALL_IMAGE_TEXT_ADDRESS:#x}")
}

/// A temporary directory in which the binary initialised a project, with signing turned off for its repository.
pub(crate) struct BinaryProject {
    executable: PathBuf,
    directory: tempfile::TempDir,
    inputs: tempfile::TempDir,
    endpoints: tempfile::TempDir,
    configuration: PathBuf,
    private_location: bool,
}

impl BinaryProject {
    /// Empty project directory without opening or initializing project state.
    pub(crate) fn unopened() -> Self {
        Self::around(tempfile::tempdir().unwrap())
    }

    /// A new project, created by `precision init`.
    pub(crate) fn new() -> Self {
        Self::with_executable(Path::new(env!("CARGO_BIN_EXE_precision")))
    }

    /// A disposable project driven by an independently packaged executable.
    pub(crate) fn with_executable(executable: &Path) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let mut project = Self::around(directory);
        project.set_executable(executable);
        let output = project.run(&["init"]);
        assert!(output.status.success(), "{}", stderr(&output));
        project.configure_identity();
        project
    }

    /// Switches the executable while keeping the same project, inputs and configuration.
    pub(crate) fn set_executable(&mut self, executable: &Path) {
        executable.clone_into(&mut self.executable);
    }

    /// A clone of the repository of this project in a directory of its own, the way a collaborator gets it.
    pub(crate) fn clone_project(&self) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let output = Command::new("git")
            .args(["clone", "--quiet"])
            .arg(self.root())
            .arg(directory.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
        let project = Self::around(directory);
        project.configure_identity();
        project
    }

    fn around(directory: tempfile::TempDir) -> Self {
        let inputs = tempfile::tempdir().unwrap();
        let configuration = inputs.path().join("configuration.toml");
        fs::write(&configuration, "").unwrap();
        Self {
            executable: PathBuf::from(env!("CARGO_BIN_EXE_precision")),
            directory,
            inputs,
            endpoints: Self::private_endpoints(),
            configuration,
            private_location: false,
        }
    }

    /// An explicit endpoint directory must be private under the caller's ordinary creation mask.
    fn private_endpoints() -> tempfile::TempDir {
        let builder = &mut tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            use precision_transport::constants::OWNER_ONLY_DIRECTORY_MODE;

            builder.permissions(fs::Permissions::from_mode(OWNER_ONLY_DIRECTORY_MODE));
        }
        builder.tempdir().unwrap()
    }

    /// The folder the commands of this project are told to publish and read addresses in.
    #[cfg(feature = "mcp")]
    pub(crate) fn endpoint_folder(&self) -> &Path {
        self.endpoints.path()
    }

    /// Replaces the configuration file the commands of this project read, which is empty at first.
    pub(crate) fn write_configuration(&self, text: &str) {
        fs::write(&self.configuration, text).unwrap();
    }

    /// The path of the configuration file the commands of this project read.
    pub(crate) fn configuration_file(&self) -> &Path {
        &self.configuration
    }

    /// The same project with its endpoint record in the private location of the user, as a default run does.
    pub(crate) fn in_private_location(mut self) -> Self {
        self.private_location = true;
        self
    }

    fn configure_identity(&self) {
        let mut config = fs::OpenOptions::new()
            .append(true)
            .open(self.root().join(".git").join("config"))
            .unwrap();
        writeln!(
            config,
            "[user]\n\tname = Test Person\n\temail = test@example.test\n[commit]\n\tgpgsign = false\n[core]\n\tlongpaths = true"
        )
        .unwrap();
    }

    /// The root of the project.
    pub(crate) fn root(&self) -> &Path {
        self.directory.path()
    }

    /// The command that runs the binary on the project with `arguments`.
    pub(crate) fn command(&self, arguments: &[&str]) -> Command {
        self.command_with_executable(&self.executable, arguments)
    }

    /// Runs another executing implementation against this project's retained configuration.
    pub(crate) fn command_with_executable(&self, executable: &Path, arguments: &[&str]) -> Command {
        let mut command = Command::new(executable);
        command.env_clear();
        // A child using the default endpoint must see the same runtime directory as its owner.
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
        if !self.private_location {
            command.env("PRECISION_ENDPOINT_DIRECTORY", self.endpoints.path());
        }
        command.env("PRECISION_CONFIG_FILE", &self.configuration);
        command.arg("--project").arg(self.root()).args(arguments);
        command
    }

    /// Runs the binary on the project and waits for it.
    pub(crate) fn run(&self, arguments: &[&str]) -> Output {
        self.command(arguments).output().unwrap()
    }

    /// [`Self::succeed`] for a command that must end within `bound`, which is killed when it does not.
    pub(crate) fn succeed_within(&self, arguments: &[&str], bound: Duration) -> String {
        let mut child = self
            .command(arguments)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr_pipe = child.stderr.take().unwrap();
        let answer = std::thread::spawn(move || {
            let mut text = String::new();
            stdout.read_to_string(&mut text).unwrap();
            text
        });
        let notices = std::thread::spawn(move || {
            let mut text = String::new();
            stderr_pipe.read_to_string(&mut text).unwrap();
            text
        });
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if started.elapsed() >= bound {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("{arguments:?} did not end within {bound:?}");
            }
            std::thread::sleep(EXIT_POLL);
        };
        let (answer, notices) = (answer.join().unwrap(), notices.join().unwrap());
        assert!(status.success(), "{arguments:?} failed: {notices}");
        answer
    }

    /// Runs the binary and asserts that it succeeded; returns what it wrote to its standard output.
    pub(crate) fn succeed(&self, arguments: &[&str]) -> String {
        let output = self.run(arguments);
        assert!(
            output.status.success(),
            "{arguments:?} failed: {}",
            stderr(&output)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    /// Writes the small image in a directory outside the project and loads it.
    pub(crate) fn load_small_image(&self) -> String {
        self.load_image("small.exe", &small_image())
    }

    /// Loads authored fixture bytes from the project's separate input directory.
    pub(crate) fn load_image(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.inputs.path().join(name);
        fs::write(&path, bytes).unwrap();
        let response = self.succeed(&["load", "--path", &path.to_string_lossy()]);
        let loaded: serde_json::Value = serde_json::from_str(&response).unwrap();
        let identity = precision_binary_model::InputIdentity::of_content(bytes).to_string();
        assert_eq!(loaded["input"], identity);
        identity
    }

    /// The small image written in a directory outside the project.
    pub(crate) fn small_image_path(&self) -> PathBuf {
        let path = self.inputs.path().join("small.exe");
        fs::write(&path, small_image()).unwrap();
        path
    }

    /// Runs the stock git executable in the project, as a test oracle only.
    pub(crate) fn git(&self, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .args(arguments)
            .current_dir(self.root())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("the git executable must be available as the test oracle");
        assert!(
            output.status.success(),
            "git {arguments:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    /// The files of the entity tree of the project.
    pub(crate) fn entity_files(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        collect(&self.root().join("precision").join("entities"), &mut files);
        files.sort();
        files
    }
}

fn collect(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, files);
        } else {
            files.push(path);
        }
    }
}

/// What the process wrote to its standard error.
pub(crate) fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A running daemon, stopped when it is dropped.
pub(crate) struct DaemonProcess {
    child: Child,
    startup_line: String,
}

impl DaemonProcess {
    /// Starts the daemon on `project` with `extra` arguments and waits for its startup line.
    pub(crate) fn start(project: &BinaryProject, extra: &[&str]) -> Self {
        Self::start_with_environment(project, extra, &[])
    }

    /// Starts the daemon like [`Self::start`] with `environment` set in its process.
    pub(crate) fn start_with_environment(
        project: &BinaryProject,
        extra: &[&str],
        environment: &[(&str, &str)],
    ) -> Self {
        Self::started(project, Self::launch(project, extra, environment, None))
    }

    /// Starts the daemon like [`Self::start`] from `working_directory`.
    #[cfg(feature = "mcp")]
    pub(crate) fn start_from(
        project: &BinaryProject,
        working_directory: &Path,
        extra: &[&str],
    ) -> Self {
        let daemon = Self::launch(project, extra, &[], Some(working_directory));
        Self::started(project, daemon)
    }

    fn started(project: &BinaryProject, mut daemon: Self) -> Self {
        if daemon.startup_line.is_empty() {
            let status = daemon.terminate().unwrap();
            let diagnostics = daemon.read_stderr();
            panic!(
                "daemon startup failed: project={}, process={}, status={status}, diagnostics={diagnostics}",
                project.root().display(),
                daemon.process_id()
            );
        }
        daemon
    }

    /// Requires actual pre-bind native abort rather than ordinary startup or killed execution.
    #[cfg(feature = "fault-injection")]
    pub(crate) fn abort_before_binding(project: &BinaryProject, extra: &[&str]) -> DaemonAbort {
        let mut daemon = Self::launch(project, extra, &[], None);
        if !daemon.ended_by_itself() {
            let status = daemon.terminate().unwrap();
            let diagnostics = daemon.read_stderr();
            panic!(
                "expected daemon abort timed out: project={}, process={}, cleanup_status={status}, diagnostics={diagnostics}",
                project.root().display(),
                daemon.process_id()
            );
        }
        let abort = DaemonAbort::builder()
            .process(daemon.process_id())
            .status(daemon.child.wait().unwrap())
            .startup_line(std::mem::take(&mut daemon.startup_line))
            .stderr(daemon.read_stderr())
            .build();
        abort.assert_expected();
        abort
    }

    fn launch(
        project: &BinaryProject,
        extra: &[&str],
        environment: &[(&str, &str)],
        working_directory: Option<&Path>,
    ) -> Self {
        let mut arguments = vec!["daemon"];
        arguments.extend_from_slice(extra);
        let mut command = project.command(&arguments);
        if let Some(directory) = working_directory {
            command.current_dir(directory);
        }
        let child = command
            .envs(environment.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut daemon = Self {
            child,
            startup_line: String::new(),
        };
        if let Err(error) =
            BufReader::new(daemon.child.stdout.take().unwrap()).read_line(&mut daemon.startup_line)
        {
            let status = daemon.terminate().unwrap();
            let diagnostics = daemon.read_stderr();
            panic!(
                "daemon startup read failed: project={}, process={}, status={status}, cause={error}, diagnostics={diagnostics}",
                project.root().display(),
                daemon.process_id()
            );
        }
        daemon.startup_line = daemon.startup_line.trim().to_owned();
        daemon
    }

    /// The first line the daemon wrote.
    pub(crate) fn startup_line(&self) -> &str {
        &self.startup_line
    }

    /// The actual child process publishing this project's endpoint.
    pub(crate) fn process_id(&self) -> u32 {
        self.child.id()
    }

    /// Waits for the daemon to end by itself and returns whether it ended; false when it still runs after ten seconds.
    #[cfg(feature = "fault-injection")]
    pub(crate) fn ended_by_itself(&mut self) -> bool {
        for _ in 0..200 {
            if self.child.try_wait().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        false
    }

    /// Stops the daemon the hard way, as a crash does.
    pub(crate) fn kill(mut self) {
        self.terminate().unwrap();
    }

    /// Stops the daemon and retains the diagnostics emitted by its actual server implementation.
    pub(crate) fn stop_with_stderr(mut self) -> String {
        self.terminate().unwrap();
        self.read_stderr()
    }

    fn read_stderr(&mut self) -> String {
        let mut diagnostics = String::new();
        self.child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut diagnostics)
            .unwrap();
        diagnostics
    }

    fn terminate(&mut self) -> io::Result<std::process::ExitStatus> {
        if self.child.try_wait()?.is_none() {
            self.child.kill()?;
        }
        self.child.wait()
    }
}

impl Drop for DaemonProcess {
    fn drop(&mut self) {
        if let Err(error) = self.terminate() {
            eprintln!("daemon process {} cleanup failed: {error}", self.child.id());
        }
    }
}
