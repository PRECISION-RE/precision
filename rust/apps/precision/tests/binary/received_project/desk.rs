//! A folder where a test plays the author of a project and the user who receives it.
//! Every git command and every run of the binary reads a git configuration of this folder alone.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, small_image};
use precision_visible_text::visible_on_one_line;

/// Characters a line of the terminal may hold: the bound of the product and the words around it.
const LONGEST_LINE: usize = 4200;

pub(super) struct Desk {
    folder: tempfile::TempDir,
    moved_aside: Cell<u32>,
}

/// A directory the binary and git run on.
pub(super) struct Project<'desk> {
    desk: &'desk Desk,
    root: PathBuf,
    endpoints: tempfile::TempDir,
}

/// A daemon of a project, stopped when it is dropped.
pub(super) struct Daemon(Child);

/// What a link of a repository names, which tells whether it was opened: a pipe of this machine that counts its
/// openings.
#[cfg(windows)]
pub(super) struct Watched {
    name: String,
    openings: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// The openings that are not of the product: those made before it ran, and those of the test.
    expected: Cell<usize>,
}

#[cfg(windows)]
impl Watched {
    pub(super) fn new(_desk: &Desk) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use tokio::net::windows::named_pipe::ServerOptions;

        static MADE: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "precision-test-{}-{}",
            std::process::id(),
            MADE.fetch_add(1, Ordering::SeqCst)
        );
        let openings = std::sync::Arc::new(AtomicUsize::new(0));
        let counted = std::sync::Arc::clone(&openings);
        let pipe = format!(r"\\.\pipe\{name}");
        let (ready, serving) = std::sync::mpsc::channel();
        // The thread serves until the test process ends.
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let mut server = ServerOptions::new()
                    .first_pipe_instance(true)
                    .create(&pipe)
                    .unwrap();
                ready.send(()).unwrap();
                loop {
                    server.connect().await.unwrap();
                    counted.fetch_add(1, Ordering::SeqCst);
                    // The next instance is there before this one goes, so no opening finds the pipe missing.
                    let next = ServerOptions::new().create(&pipe).unwrap();
                    drop(std::mem::replace(&mut server, next));
                }
            });
        });
        serving.recv().unwrap();
        Self {
            name,
            openings,
            expected: Cell::new(0),
        }
    }

    /// The text of a link that leads there.
    pub(super) fn target(&self) -> String {
        format!("//localhost/pipe/{}", self.name)
    }

    fn openings(&self) -> usize {
        // An opening is counted by the serving thread, shortly after it was made.
        std::thread::sleep(std::time::Duration::from_millis(200));
        self.openings.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Takes what was opened so far, by git for one, as not the product's.
    pub(super) fn forget(&self) {
        self.expected.set(self.openings());
    }

    /// Fails the test when the pipe was opened, then opens it itself, which proves that openings are counted.
    pub(super) fn assert_unopened(&self) {
        assert_eq!(
            self.openings(),
            self.expected.get(),
            "the target of the link was opened"
        );
        drop(fs::File::open(format!(r"\\.\pipe\{}", self.name)).unwrap());
        self.expected.set(self.expected.get() + 1);
        assert_eq!(
            self.openings(),
            self.expected.get(),
            "the pipe counts nothing"
        );
    }
}

/// What a link of a repository names, which tells whether it was followed: a folder that this account cannot enter,
/// so that whatever is asked through the link fails and says so.
#[cfg(unix)]
pub(super) struct Watched(PathBuf);

#[cfg(unix)]
impl Watched {
    pub(super) fn new(desk: &Desk) -> Self {
        use std::os::unix::fs::PermissionsExt;

        let folder = desk.path("closed");
        fs::create_dir(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
        Self(folder)
    }

    pub(super) fn target(&self) -> String {
        self.0.display().to_string()
    }

    /// A folder keeps no count, so nothing is set aside.
    pub(super) fn forget(&self) {
        self.assert_unopened();
    }

    /// What the product answered is the proof here: asked through the link, it could only fail.
    /// That holds as long as this account does not enter the folder.
    pub(super) fn assert_unopened(&self) {
        assert!(
            fs::read_dir(&self.0).is_err(),
            "this account enters the folder, which then proves nothing"
        );
    }
}

#[cfg(unix)]
impl Drop for Watched {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;

        fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700)).ok();
    }
}

impl Desk {
    /// Whether this git makes a repository with `option`, and says by name when a test is left out.
    pub(super) fn knows(option: &str, test: &str) -> bool {
        let folder = tempfile::tempdir().unwrap();
        let made = Command::new("git")
            .args(["init", "-q", option])
            .current_dir(folder.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        if !made.status.success() {
            eprintln!("skipped {test}: this git does not know {option}");
        }
        made.status.success()
    }

    pub(super) fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::write(
            folder.path().join("gitconfig"),
            "[user]\n\tname = Test Person\n\temail = test@example.test\n[commit]\n\tgpgsign = false\n\
             [core]\n\tautocrlf = false\n\tlongpaths = true\n[init]\n\tdefaultBranch = main\n",
        )
        .unwrap();
        fs::write(folder.path().join("configuration.toml"), "").unwrap();
        Self {
            folder,
            moved_aside: Cell::new(0),
        }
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

    /// A new repository that holds no project.
    pub(super) fn repository(&self, name: &str) -> Project<'_> {
        self.repository_with(name, &[])
    }

    /// A new repository made with `options` of `git init`.
    pub(super) fn repository_with(&self, name: &str, options: &[&str]) -> Project<'_> {
        let root = self.path(name);
        fs::create_dir(&root).unwrap();
        let project = self.at(root);
        let mut arguments = vec!["init", "-q"];
        arguments.extend_from_slice(options);
        project.git(&arguments);
        project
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
        let mut command = self.product();
        command.arg("--project").arg(&self.root).args(arguments);
        command
    }

    /// The binary in the environment of the test, no project named.
    fn product(&self) -> Command {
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
            .env("GIT_CONFIG_GLOBAL", self.desk.path("gitconfig"));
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

    /// What the binary said on its error output of a command that succeeded.
    pub(super) fn warned(&self, arguments: &[&str]) -> String {
        let output = self.run(arguments);
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(
            output.status.success(),
            "{arguments:?} on {} failed: {said}",
            self.root.display()
        );
        said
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

    pub(super) fn commit(&self, subject: &str) {
        self.git(&["commit", "-q", "-m", subject]);
    }

    /// Stages `path` as a symbolic link to `target`, without making it in this working tree.
    pub(super) fn track_link(&self, path: &str, target: &str) {
        self.git(&["rm", "-r", "-q", "--cached", "--ignore-unmatch", path]);
        self.track(path, "120000", target);
    }

    /// Commits a tree of this repository that holds a link to `target` under `link` and an empty folder under
    /// `folder`, and beside them the folder `kept` with a file.
    pub(super) fn commit_link_beside_an_empty_folder(
        &self,
        link: &str,
        folder: &str,
        target: &str,
        kept: &str,
    ) {
        let empty = self.fed(&["mktree"], b"");
        let file = format!("100644 blob {}\tnotes.txt\0", self.blob("notes\n"));
        let below = self.fed(&["mktree", "-z"], file.as_bytes());
        let entries = format!(
            "120000 blob {}\t{link}\x00040000 tree {}\t{folder}\x00040000 tree {}\t{kept}\0",
            self.blob(target),
            empty.trim(),
            below.trim()
        );
        let tree = self.fed(&["mktree", "-z"], entries.as_bytes());
        let commit = self.git(&["commit-tree", "-m", "a link and a folder", tree.trim()]);
        self.git(&["update-ref", "HEAD", commit.trim()]);
    }

    /// Stages `path` as a program holding `text`.
    pub(super) fn track_executable(&self, path: &str, text: &str) {
        self.track(path, "100755", text);
    }

    /// Stages `path` as a file holding `text`, under this exact name.
    pub(super) fn track_text(&self, path: &str, text: &str) {
        self.track(path, "100644", text);
    }

    fn track(&self, path: &str, mode: &str, content: &str) {
        let blob = self.blob(content);
        self.git(&[
            "-c",
            "core.protectNTFS=false",
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("{mode},{blob},{path}"),
        ]);
    }

    /// Stages a file holding `text` under a name of any bytes, as another system can record it.
    pub(super) fn track_bytes(&self, path: &[u8], text: &str) {
        let mut record = format!("100644 {}\t", self.blob(text)).into_bytes();
        record.extend_from_slice(path);
        record.push(0);
        self.fed(&["update-index", "-z", "--index-info"], &record);
    }

    fn blob(&self, content: &str) -> String {
        let written = self.fed(&["hash-object", "-w", "--stdin"], content.as_bytes());
        written.trim().to_owned()
    }

    /// git given `input` to read.
    fn fed(&self, arguments: &[&str], input: &[u8]) -> String {
        let mut child = self
            .desk
            .git_command(&self.root)
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "git {arguments:?} failed");
        String::from_utf8(output.stdout).unwrap()
    }

    /// A clone of `source` whose files are not checked out: what it tracks is in its commit alone.
    pub(super) fn clone_without_files(&self, source: &Project<'_>, name: &str) -> Project<'_> {
        let root = self.desk.path(name);
        let output = self
            .desk
            .git_command(&self.desk.path(""))
            .args(["clone", "-q", "-n"])
            .arg(&source.root)
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let project = self.desk.at(root);
        project.identify();
        project
    }

    /// The one folder of this directory, the repository aside, under the name git gave it.
    pub(super) fn folder(&self) -> PathBuf {
        let mut folders = fs::read_dir(&self.root)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_dir() && !path.ends_with(".git"));
        let folder = folders.next().expect("the clone made a folder");
        assert!(folders.next().is_none());
        folder
    }

    pub(super) fn tracked(&self, path: &str) -> String {
        self.git(&["ls-files", "--", path])
    }

    /// Whether any commit of the repository holds `text`.
    pub(super) fn history_holds(&self, text: &str) -> bool {
        let everything = self.git(&["log", "--all", "-p", "--text", "--no-renames"]);
        everything.contains(text)
    }

    /// The files of the project tree and the commit of the branch.
    pub(super) fn tree(&self) -> (String, BTreeMap<PathBuf, Vec<u8>>) {
        let mut files = BTreeMap::new();
        collect(&self.root.join("precision"), &mut files);
        (self.git(&["rev-parse", "HEAD"]), files)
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

    pub(super) fn daemon(&self) -> Daemon {
        let mut child = self
            .command(&["daemon"])
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut startup = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut startup)
            .unwrap();
        assert!(!startup.is_empty(), "the daemon did not start");
        Daemon(child)
    }

    /// Does what the refusal of `arguments` says, step by step and word for word. A step it cannot do fails the
    /// test. The user who met the refusal stands in his project until a step sends him elsewhere.
    pub(super) fn follow(&self, refusal: &str, arguments: &[&str]) {
        self.follow_from(&self.root, refusal, arguments);
    }

    /// [`Self::follow`] for a user who stands in `folder` when he reads the refusal.
    pub(super) fn follow_from(&self, folder: &Path, refusal: &str, arguments: &[&str]) {
        let mut lines = refusal
            .lines()
            .skip_while(|line| !line.starts_with("  remedy: "));
        let first = lines.next().expect("the refusal says what to do");
        let steps = std::iter::once(&first["  remedy: ".len()..]).chain(
            lines
                .take_while(|line| line.starts_with("    "))
                .map(str::trim),
        );
        let mut terminal = Terminal {
            folder: folder.to_path_buf(),
            start: folder.to_path_buf(),
            arguments,
            untracking: None,
        };
        for step in steps {
            self.follow_step(step, &mut terminal);
        }
    }

    fn follow_step(&self, step: &str, terminal: &mut Terminal<'_>) {
        let after = |prefix: &str| step.strip_prefix(prefix);
        if let Some(path) = after("path: ") {
            self.untrack(path, terminal);
            return;
        }
        if let Some(repository) = terminal.untracking.take() {
            self.commit_the_removal(&repository);
        }
        if let Some(place) = after("delete the link itself, not what it leads to: ") {
            delete_link(&found(place));
        } else if let Some(line) = after("then run: ") {
            self.shell(line, &terminal.folder);
        } else if let Some(place) =
            after("then run precision init with --project naming this folder: ")
        {
            self.desk.at(found(place)).succeed(&["init"]);
        } else if let Some(place) =
            after("set this folder aside, and keep it until you know whether it is yours: ")
                .or_else(|| after("set this aside, and keep it: "))
        {
            let aside = self.desk.moved_aside.get() + 1;
            self.desk.moved_aside.set(aside);
            fs::rename(found(place), self.desk.path(&format!("aside-{aside}"))).unwrap();
        } else if let Some(place) = after("go to this folder in a terminal: ") {
            terminal.folder = found(place);
        } else if let Some(line) = after("stop tracking it: ")
            .or_else(|| after("then: "))
            .or_else(|| after("if you trust what is in it, run: "))
        {
            self.shell(line, &terminal.folder);
        } else if let Some(place) =
            after("stop tracking the paths below, and commit their removal, in this repository: ")
        {
            terminal.untracking = Some(found(place));
        } else if let Some((_, place)) = step
            .strip_prefix("if you trust what is in it, add ")
            .and_then(|words| words.split_once("global git configuration"))
        {
            let place = place.split_once(": ").expect(step).1;
            // The user writes what the words tell him to, and nothing more.
            let mut directory = found(place).display().to_string();
            if step.contains(r"with each \ written as /") {
                directory = directory.replace('\\', "/");
            }
            self.git(&["config", "--global", "--add", "safe.directory", &directory]);
        } else if step == "then run the command again" {
            self.again(terminal);
        } else if step == "then go back to where you were, and run the command again" {
            terminal.folder.clone_from(&terminal.start);
            self.again(terminal);
        } else {
            assert!(
                step.starts_with("a state you made yourself"),
                "a step no user could type: {step}"
            );
        }
    }

    /// The refused command, typed where the user stands: the project is the folder he is in.
    fn again(&self, terminal: &Terminal<'_>) {
        let output = self
            .product()
            .current_dir(&terminal.folder)
            .args(terminal.arguments)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{:?} again in {} failed: {}",
            terminal.arguments,
            terminal.folder.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// What a user does with his git client for one line of the paths to stop tracking.
    fn untrack(&self, path: &str, terminal: &Terminal<'_>) {
        let repository = terminal
            .untracking
            .as_deref()
            .expect("the paths follow the step that names their repository");
        let patterns = if path.starts_with("every file and folder named .precision") {
            vec![
                ":(top,glob,icase)**/.precision/**",
                ":(top,glob,icase)**/.precision",
            ]
        } else {
            vec![path]
        };
        let output = self
            .desk
            .git_command(repository)
            .args(["rm", "-r", "-q", "--cached", "--ignore-unmatch", "--"])
            .args(patterns)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn commit_the_removal(&self, repository: &Path) {
        let output = self
            .desk
            .git_command(repository)
            .args(["commit", "-q", "-m", "stop tracking the local state"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }

    /// Runs one line as the command prompt of the system reads it, from `folder`, the product and git installed.
    fn shell(&self, line: &str, folder: &Path) {
        #[cfg(windows)]
        let mut command = {
            use std::os::windows::process::CommandExt;

            let mut command = Command::new("cmd");
            command.raw_arg(format!("/D /S /C \"{line}\""));
            command
        };
        #[cfg(not(windows))]
        let mut command = {
            let mut command = Command::new("sh");
            command.args(["-c", line]);
            command
        };
        let installed = Path::new(env!("CARGO_BIN_EXE_precision"))
            .parent()
            .unwrap()
            .to_path_buf();
        let search = std::env::var_os("PATH").unwrap_or_default();
        let search =
            std::env::join_paths(std::iter::once(installed).chain(std::env::split_paths(&search)))
                .unwrap();
        let output = command
            .current_dir(folder)
            .env("PATH", search)
            // The command prompt as it is installed looks in its own folder first.
            .env_remove("NoDefaultCurrentDirectoryInExePath")
            .env("PRECISION_ENDPOINT_DIRECTORY", self.endpoints.path())
            .env(
                "PRECISION_CONFIG_FILE",
                self.desk.path("configuration.toml"),
            )
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.desk.path("gitconfig"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{line} failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// The terminal of the user as he follows the steps.
struct Terminal<'command> {
    /// The folder it stands in.
    folder: PathBuf,
    /// The folder it stood in when the command was refused.
    start: PathBuf,
    /// The command that was refused.
    arguments: &'command [&'command str],
    /// The repository whose paths he is told to stop tracking, until their removal is committed.
    untracking: Option<PathBuf>,
}

impl Daemon {
    pub(super) fn stop(mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if self.0.kill().is_ok() {
            self.0.wait().ok();
        }
    }
}

/// The entry a step names: a path written out, or the words that say which entry it is from a folder that can be
/// written, read as a user reads them.
fn found(place: &str) -> PathBuf {
    let Some((folder, names)) = place
        .strip_prefix("from the folder ")
        .and_then(|words| words.split_once(", through: "))
    else {
        return PathBuf::from(place);
    };
    names
        .split(", then in it ")
        .fold(PathBuf::from(folder), |folder, name| {
            let Some(read) = name
                .strip_prefix("the entry whose name reads ")
                .and_then(|name| name.strip_suffix(" (it cannot be written exactly)"))
            else {
                return folder.join(name);
            };
            let mut entries = fs::read_dir(&folder)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .filter(|entry| visible_on_one_line(&entry.to_string_lossy()) == read);
            let entry = entries.next().expect("an entry of that name is there");
            assert!(entries.next().is_none(), "two entries read alike: {read}");
            folder.join(entry)
        })
}

/// Makes `link` lead to the folder `target`: a junction on Windows, which needs no right, a symbolic link elsewhere.
pub(super) fn link_to_folder(link: &Path, target: &Path) {
    #[cfg(windows)]
    {
        // The command prompt reads a forward slash as the start of a switch.
        let status = Command::new("cmd")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(link.components().collect::<PathBuf>())
            .arg(target)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// Copies the folder `from` with everything in it.
pub(super) fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Removes the link at `path` and nothing of what it leads to.
fn delete_link(path: &Path) {
    let metadata = fs::symlink_metadata(path).unwrap();
    assert!(
        metadata.file_type().is_symlink(),
        "{} is no link",
        path.display()
    );
    #[cfg(windows)]
    if std::os::windows::fs::FileTypeExt::is_symlink_dir(&metadata.file_type()) {
        fs::remove_dir(path).unwrap();
        return;
    }
    fs::remove_file(path).unwrap();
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
