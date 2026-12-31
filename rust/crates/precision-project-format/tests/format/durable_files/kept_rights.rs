//! A replaced file keeps its access rights, or stays as it is.

use std::env;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use precision_project_format::{
    FileChange, FileChangeError, FileChangeRefusal, HeldFileWait, change_file_over,
    check_replaceable,
};
use precision_resource_bounds::ResourceBounds;

use super::constants::{
    ENTITY_FILE_NAME, EVERY_ACCOUNT, FILE_ATTRIBUTE_HIDDEN, NAMES_OF_A_FILE, ORIGINAL_BYTES,
    REPLACEMENT_BYTES,
};
use super::icacls::icacls;

/// A file alone in its directory.
struct Alone {
    directory: tempfile::TempDir,
    path: PathBuf,
    /// Holds the other names of the file, on the same volume.
    names: tempfile::TempDir,
}

impl Alone {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(ENTITY_FILE_NAME);
        fs::write(&path, ORIGINAL_BYTES).unwrap();
        Self {
            directory,
            path,
            names: tempfile::tempdir().unwrap(),
        }
    }

    /// Gives the file as many names as its volume allows, so that it takes no other.
    fn fill_its_names(&self) {
        for number in 1..NAMES_OF_A_FILE {
            fs::hard_link(&self.path, self.names.path().join(number.to_string())).unwrap();
        }
        assert!(fs::hard_link(&self.path, self.names.path().join("one-more")).is_err());
    }

    fn change(&self) -> Result<FileChange, FileChangeError> {
        change_file_over(
            &self.path,
            Some(REPLACEMENT_BYTES),
            &ResourceBounds::default(),
            &mut HeldFileWait::default(),
            |found| found == Some(ORIGINAL_BYTES),
        )
    }

    fn files(&self) -> usize {
        fs::read_dir(self.directory.path()).unwrap().count()
    }

    fn hide(&self) {
        let hidden = Command::new("attrib")
            .arg("+h")
            .arg(&self.path)
            .status()
            .unwrap();
        assert!(hidden.success());
    }

    fn is_hidden(&self) -> bool {
        fs::metadata(&self.path).unwrap().file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
    }

    /// The check before a change and the change itself both refuse, as `refused`, and leave the file as it was.
    fn assert_refused(&self, refused: fn(&FileChangeRefusal) -> bool) {
        let held = rights(&self.path);

        let checked = check_replaceable(&self.path).unwrap_err();
        let outcome = self.change();

        assert!(
            FileChangeRefusal::carried_by(&checked).is_some_and(refused),
            "{checked:?}"
        );
        let Err(FileChangeError::Change(error)) = outcome else {
            panic!("a refused change is required: {outcome:?}");
        };
        assert!(
            FileChangeRefusal::carried_by(&error).is_some_and(refused),
            "{error:?}"
        );
        assert_eq!(fs::read(&self.path).unwrap(), ORIGINAL_BYTES);
        assert_eq!(rights(&self.path), held);
        assert_eq!(self.files(), 1);
    }
}

/// The account that runs the tests, as `icacls` names it.
fn account() -> String {
    format!(
        "{}\\{}",
        env::var("USERDOMAIN").unwrap(),
        env::var("USERNAME").unwrap()
    )
}

/// The access rights of `path` as `icacls` prints them.
fn rights(path: &Path) -> String {
    icacls(path, &[])
}

#[test]
fn a_file_that_takes_no_second_name_keeps_its_rights_and_its_attributes() {
    for inheritance in ["/inheritance:e", "/inheritance:r"] {
        let file = Alone::new();
        file.fill_its_names();
        let full = format!("{}:(F)", account());
        let everyone = format!("{EVERY_ACCOUNT}:(R)");
        icacls(
            &file.path,
            &[inheritance, "/grant:r", &full, "/grant", &everyone],
        );
        file.hide();
        let held = rights(&file.path);

        let change = file.change().unwrap();

        assert_eq!(change, FileChange::Made);
        assert_eq!(fs::read(&file.path).unwrap(), REPLACEMENT_BYTES);
        assert_eq!(rights(&file.path), held, "{inheritance}");
        assert!(file.is_hidden());
        assert_eq!(file.files(), 1);
    }
}

#[test]
fn a_file_whose_rights_refuse_writing_is_replaced_and_keeps_them() {
    let account = account();
    // What the account may do with the file, or what it is denied.
    let cases = [
        ("read, execute and delete", false, "(RX,D)"),
        ("read alone", false, "(R)"),
        ("writing denied", true, "(WD,AD,WEA,WA)"),
        ("writing attributes denied", true, "(WA)"),
    ];
    for (case, denied, right) in cases {
        let file = Alone::new();
        // The directory lets the account remove what it holds, whatever the rights of each file say.
        icacls(
            file.directory.path(),
            &[
                "/inheritance:r",
                "/grant:r",
                &format!("{account}:(OI)(CI)(F)"),
            ],
        );
        file.hide();
        let entry = format!("{account}:{right}");
        if denied {
            icacls(&file.path, &["/deny", &entry]);
        } else {
            icacls(&file.path, &["/inheritance:r", "/grant:r", &entry]);
        }
        let held = rights(&file.path);

        check_replaceable(&file.path).unwrap();
        let change = file.change().unwrap();

        assert_eq!(change, FileChange::Made, "{case}");
        assert_eq!(fs::read(&file.path).unwrap(), REPLACEMENT_BYTES, "{case}");
        assert_eq!(rights(&file.path), held, "{case}");
        assert!(file.is_hidden(), "{case}");
        assert_eq!(file.files(), 1, "{case}");
    }
}

#[test]
fn a_closed_file_whose_rights_cannot_be_given_stays_as_it_is() {
    for no_second_name in [false, true] {
        let file = Alone::new();
        if no_second_name {
            file.fill_its_names();
        }
        let account = account();
        let full = format!("{account}:(F)");
        icacls(&file.path, &["/inheritance:r", "/grant:r", &full]);
        // A new file of this directory lets neither its account nor its owner change its rights.
        icacls(
            file.directory.path(),
            &[
                "/inheritance:r",
                "/grant:r",
                &full,
                &format!("{account}:(OI)(IO)(M)"),
                "*S-1-3-4:(OI)(IO)(M)",
            ],
        );

        file.assert_refused(|refusal| {
            matches!(refusal, FileChangeRefusal::RightsNotCarried { .. })
        });
    }
}

#[test]
fn a_directory_that_takes_no_new_file_refuses_the_change_by_name() {
    let file = Alone::new();
    icacls(
        file.directory.path(),
        &["/deny", &format!("{EVERY_ACCOUNT}:(WD)")],
    );

    file.assert_refused(|refusal| matches!(refusal, FileChangeRefusal::Denied { .. }));

    icacls(file.directory.path(), &["/remove:d", EVERY_ACCOUNT]);
}

#[test]
fn a_file_that_cannot_be_deleted_is_refused_by_the_check_as_by_the_change() {
    let file = Alone::new();
    icacls(&file.path, &["/deny", &format!("{EVERY_ACCOUNT}:(DE)")]);
    icacls(
        file.directory.path(),
        &["/deny", &format!("{EVERY_ACCOUNT}:(DC)")],
    );

    file.assert_refused(|refusal| matches!(refusal, FileChangeRefusal::Denied { .. }));

    icacls(file.directory.path(), &["/remove:d", EVERY_ACCOUNT]);
    icacls(&file.path, &["/remove:d", EVERY_ACCOUNT]);
}
