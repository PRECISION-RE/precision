//! Commands given while another program changes the files of the tree: what that program wrote stays.

use std::error::Error;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::thread;

use precision_claims::{Claim, SourceClass};
use precision_journal::{AppendOutcome, ContentDigest, JournalError, RecoveryConflict, Sequence};
use precision_project_format::EntityFile;

use super::constants::{
    HOLD_INSTANT, SHARE_NOTHING, SHARE_READ, SHARE_READ_WRITE, SHARE_READ_WRITE_DELETE,
};
use super::hold::{reader, wait_until_recorded, writer};
use crate::common::{Project, assert_request, element, name_claim};

/// Address of the first entity of a test, the first one a command writes.
const FIRST: u64 = 0x1000;

/// Address of the second entity of a test, written after the first.
const SECOND: u64 = 0x2000;

fn claim(address: u64, name: &str) -> Claim {
    name_claim(address, name, SourceClass::HumanDecision)
}

/// The bytes a program other than the journal writes into the entity file at `address`.
fn outside_bytes(address: u64) -> Vec<u8> {
    EntityFile::builder()
        .element(element(address))
        .claims([claim(address, "written outside")])
        .build()
        .unwrap()
        .to_bytes()
        .unwrap()
}

/// A project whose entry 1 wrote an entity file at each of `addresses`.
fn project_holding(addresses: &[u64]) -> Project {
    let project = Project::new();
    let claims: Vec<Claim> = addresses
        .iter()
        .map(|address| claim(*address, "first"))
        .collect();
    project
        .journal
        .append(&assert_request(&claims))
        .unwrap()
        .continue_value()
        .expect("append completed");
    project
}

/// Replaces what `file`, opened by the caller, holds with `bytes`, and closes it.
fn write_and_close(mut file: File, bytes: &[u8]) {
    file.set_len(0).unwrap();
    file.write_all(bytes).unwrap();
}

/// The message of `error` and of each of its causes.
fn chain(error: &dyn Error) -> String {
    std::iter::successors(Some(error), |&cause| cause.source())
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ")
}

/// Asserts that the command was recorded, was not written over `outside`, and says why.
fn assert_recorded_and_refused(
    project: &Project,
    error: &JournalError,
    path: &Path,
    outside: &[u8],
) {
    assert_eq!(fs::read(path).unwrap(), outside);
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(1)
    );
    let JournalError::Unwritten { sequence, source } = error else {
        panic!("a recorded and unwritten entry required: {error:?}");
    };
    assert_eq!(*sequence, Sequence::new(2));
    let JournalError::Recovery(conflict) = &**source else {
        panic!("a divergence required: {source:?}");
    };
    assert!(matches!(
        &**conflict,
        RecoveryConflict::FileDiverged { file, found, .. }
            if project.root().join(file.relative_path()) == path
                && *found == Some(ContentDigest::of(outside))
    ));
    let message = chain(error);
    assert!(message.contains("do not give it again"), "{message}");
}

/// A program opens an entity file for writing with `share`, then writes it and closes it while a command waits.
fn assert_a_writer_keeps_its_content(share: u32) {
    let project = project_holding(&[FIRST]);
    let path = project.file_of(FIRST);
    let outside = outside_bytes(FIRST);
    let held = writer(&path, share);

    let error = thread::scope(|scope| {
        scope.spawn(|| {
            wait_until_recorded(&project, Sequence::new(2));
            write_and_close(held, &outside);
        });
        project
            .journal
            .append(&assert_request(&[claim(FIRST, "second")]))
    })
    .unwrap_err();

    assert_recorded_and_refused(&project, &error, &path, &outside);
}

#[test]
fn a_writer_that_shares_nothing_keeps_what_it_writes_before_it_closes() {
    assert_a_writer_keeps_its_content(SHARE_NOTHING);
}

#[test]
fn a_writer_that_shares_reading_keeps_what_it_writes_before_it_closes() {
    assert_a_writer_keeps_its_content(SHARE_READ);
}

#[test]
fn a_writer_that_shares_reading_and_writing_keeps_what_it_writes_before_it_closes() {
    assert_a_writer_keeps_its_content(SHARE_READ_WRITE);
}

#[test]
fn a_writer_that_shares_everything_keeps_what_it_writes_before_it_closes() {
    assert_a_writer_keeps_its_content(SHARE_READ_WRITE_DELETE);
}

#[test]
fn a_file_changed_while_another_file_of_the_command_is_waited_for_keeps_its_content() {
    let project = project_holding(&[FIRST, SECOND]);
    let second = project.file_of(SECOND);
    let outside = outside_bytes(SECOND);
    let held = reader(&project.file_of(FIRST), SHARE_READ);

    let error = thread::scope(|scope| {
        scope.spawn(|| {
            wait_until_recorded(&project, Sequence::new(2));
            fs::write(&second, &outside).unwrap();
            drop(held);
        });
        project.journal.append(&assert_request(&[
            claim(FIRST, "second"),
            claim(SECOND, "second"),
        ]))
    })
    .unwrap_err();

    assert_recorded_and_refused(&project, &error, &second, &outside);
}

#[test]
fn a_command_waits_for_a_holder_that_shares_nothing_for_an_instant() {
    let project = project_holding(&[FIRST]);
    let held = reader(&project.file_of(FIRST), SHARE_NOTHING);

    let outcome = thread::scope(|scope| {
        scope.spawn(move || {
            thread::sleep(HOLD_INSTANT);
            drop(held);
        });
        project
            .journal
            .append(&assert_request(&[claim(FIRST, "second")]))
    })
    .unwrap()
    .continue_value()
    .expect("append completed");

    assert_eq!(
        outcome,
        AppendOutcome::Committed {
            sequence: Sequence::new(2)
        }
    );
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(2)
    );
}

#[test]
fn a_read_only_file_is_refused_and_named() {
    let project = project_holding(&[FIRST]);
    let path = project.file_of(FIRST);
    let writable = fs::metadata(&path).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&path, read_only).unwrap();

    let error = project
        .journal
        .append(&assert_request(&[claim(FIRST, "second")]))
        .unwrap_err();

    fs::set_permissions(&path, writable).unwrap();
    let message = chain(&error);
    assert!(message.contains("read-only"), "{message}");
}

#[test]
fn a_recorded_command_says_so_and_the_next_command_writes_it_first() {
    let project = project_holding(&[FIRST]);
    let path = project.file_of(FIRST);
    let held = reader(&path, SHARE_READ);
    let request = assert_request(&[claim(FIRST, "second")]);

    let recorded = project.journal.append(&request).unwrap_err();
    let blocked = project
        .journal
        .append(&assert_request(&[claim(SECOND, "third")]))
        .unwrap_err();
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(2));

    let message = chain(&recorded);
    for part in [
        "recorded as entry 2",
        "do not give it again",
        "close that program",
    ] {
        assert!(message.contains(part), "{part}: {message}");
    }
    let message = chain(&blocked);
    for part in [
        "this command is not recorded",
        "entry 2",
        "close that program",
    ] {
        assert!(message.contains(part), "{part}: {message}");
    }

    drop(held);
    let events = project.journal.subscribe();
    let outcome = project
        .journal
        .append(&assert_request(&[claim(SECOND, "third")]))
        .unwrap()
        .continue_value()
        .expect("append completed");

    assert_eq!(
        outcome,
        AppendOutcome::Committed {
            sequence: Sequence::new(3)
        }
    );
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(3)
    );
    let written = EntityFile::parse(
        element(FIRST),
        &fs::read(&path).unwrap(),
        project.journal.bounds(),
    )
    .unwrap();
    assert_eq!(written.claims().len(), 2);
    let announced: Vec<Sequence> = events.try_iter().map(|event| event.sequence()).collect();
    assert_eq!(announced, [Sequence::new(2), Sequence::new(3)]);
}
