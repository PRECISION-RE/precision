use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::file_in_flight_error::FileInFlightError;
use crate::record::DuplicateRecordedPass;
use precision_pass_host::{InFlightRecord, InvocationCount, PassIdentity, PassOrigin, RecordError};
use precision_project_format::{remove_file, replace_file};
use serde::{Deserialize, Serialize};

/// A pass as the file records it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordedPass {
    origin: String,
    name: String,
    #[serde(default = "one_invocation")]
    #[serde(with = "precision_decimal_integer::decimal_string")]
    count: u64,
}

fn one_invocation() -> u64 {
    InvocationCount::default().get()
}

/// A pass as read from the file: the count is a JSON number of the previous representation or its decimal string.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviousRecordedPass {
    origin: String,
    name: String,
    #[serde(default = "one_invocation")]
    #[serde(deserialize_with = "precision_decimal_integer::legacy_integer::deserialize")]
    count: u64,
}

impl From<PreviousRecordedPass> for RecordedPass {
    fn from(pass: PreviousRecordedPass) -> Self {
        Self {
            origin: pass.origin,
            name: pass.name,
            count: pass.count,
        }
    }
}

impl RecordedPass {
    fn of(identity: &PassIdentity) -> Self {
        Self {
            origin: identity.origin().name().to_owned(),
            name: identity.name().to_owned(),
            count: one_invocation(),
        }
    }

    /// The identity this entry stands for, `None` for an origin this program does not know.
    fn identity(&self) -> Option<PassIdentity> {
        let origin = [PassOrigin::BuiltIn, PassOrigin::Extension]
            .into_iter()
            .find(|origin| origin.name() == self.origin)?;
        PassIdentity::builder()
            .origin(origin)
            .name(&self.name)
            .build()
            .ok()
    }
}

/// The passes running at this moment, kept in a file of the local state of the project.
///
/// Invocation counts are durable before execution and cleared after final completion.
/// Interrupted identities are returned by [`FileInFlightRecord::take_survivors`].
#[derive(Debug)]
pub struct FileInFlightRecord {
    path: PathBuf,
    /// The links that stood at the folder of the file and at the file when the record was made.
    links: [Option<PathBuf>; 2],
    turn: Mutex<()>,
}

impl FileInFlightRecord {
    /// The record kept in the file at `path`, whose folder has been judged.
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self {
            links: links_at(&path),
            path,
            turn: Mutex::new(()),
        }
    }

    /// Refuses a link put at the file or at its folder since the record was made: nothing is read or written where
    /// the author of a pull chose. Neither look follows.
    fn look(&self) -> io::Result<()> {
        if links_at(&self.path) == self.links {
            return Ok(());
        }
        Err(io::Error::other(FileInFlightError::Linked {
            path: self.path.clone(),
        }))
    }

    /// Interrupted identities, consumed once for restart disabling.
    ///
    /// # Errors
    ///
    /// [`RecordError`] when the file cannot be read or cleared.
    pub fn take_survivors(&self) -> Result<Vec<PassIdentity>, RecordError> {
        let _turn = self.lock();
        let survivors = self
            .read()
            .map_err(RecordError::clear_failed)?
            .iter()
            .filter_map(RecordedPass::identity)
            .collect();
        remove_file(&self.path).map_err(RecordError::clear_failed)?;
        Ok(survivors)
    }

    fn read(&self) -> io::Result<Vec<RecordedPass>> {
        self.look()?;
        match fs::read(&self.path) {
            Ok(bytes) => {
                let mut deserializer = serde_json::Deserializer::from_slice(&bytes);
                let passes: Vec<RecordedPass> = serde_path_to_error::deserialize::<
                    _,
                    Vec<PreviousRecordedPass>,
                >(&mut deserializer)
                .map_err(|failure| {
                    io::Error::other(FileInFlightError::Unreadable {
                        path: self.path.clone(),
                        field: failure.path().to_string(),
                        source: failure.into_inner(),
                    })
                })?
                .into_iter()
                .map(RecordedPass::from)
                .collect();
                let mut identities = BTreeSet::new();
                for pass in &passes {
                    InvocationCount::new(pass.count).map_err(io::Error::other)?;
                    if !identities.insert((&pass.origin, &pass.name)) {
                        return Err(io::Error::other(DuplicateRecordedPass {
                            origin: pass.origin.clone(),
                            name: pass.name.clone(),
                        }));
                    }
                }
                Ok(passes)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    fn write(&self, passes: &[RecordedPass]) -> io::Result<()> {
        self.look()?;
        if passes.is_empty() {
            return remove_file(&self.path);
        }
        let bytes = serde_json::to_vec(passes).map_err(io::Error::other)?;
        replace_file(&self.path, &bytes)
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.turn.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where the links at the folder of `path` and at `path` lead, `None` for what is no link; read without following.
fn links_at(path: &Path) -> [Option<PathBuf>; 2] {
    [
        path.parent().and_then(|folder| fs::read_link(folder).ok()),
        fs::read_link(path).ok(),
    ]
}

impl InFlightRecord for FileInFlightRecord {
    fn begin(&self, identity: &PassIdentity) -> Result<(), RecordError> {
        let _turn = self.lock();
        let mut passes = self.read().map_err(RecordError::write_failed)?;
        let mut pass = RecordedPass::of(identity);
        if let Some(recorded) = passes
            .iter_mut()
            .find(|recorded| recorded.origin == pass.origin && recorded.name == pass.name)
        {
            recorded.count = InvocationCount::new(recorded.count)
                .and_then(InvocationCount::increment)
                .map_err(RecordError::write_failed)?
                .get();
        } else {
            pass.count = InvocationCount::default().get();
            passes.push(pass);
            passes.sort_unstable();
        }
        self.write(&passes).map_err(RecordError::write_failed)
    }

    fn end(&self, identity: &PassIdentity) -> Result<(), RecordError> {
        let _turn = self.lock();
        let mut passes = self.read().map_err(RecordError::clear_failed)?;
        let pass = RecordedPass::of(identity);
        if let Some((index, recorded)) = passes
            .iter_mut()
            .enumerate()
            .find(|(_, recorded)| recorded.origin == pass.origin && recorded.name == pass.name)
        {
            match InvocationCount::new(recorded.count)
                .map_err(RecordError::clear_failed)?
                .decrement()
            {
                Some(count) => recorded.count = count.get(),
                None => {
                    passes.remove(index);
                }
            }
        }
        self.write(&passes).map_err(RecordError::clear_failed)
    }
}

#[cfg(test)]
mod tests {
    use precision_pass_host::{InFlightRecord, PassIdentity};

    use super::FileInFlightRecord;
    use crate::file_in_flight_error::FileInFlightError;

    fn identity(name: &str) -> PassIdentity {
        PassIdentity::built_in(name).unwrap()
    }

    #[test]
    fn a_pass_that_began_and_did_not_end_survives_a_death() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("in-flight.json");
        FileInFlightRecord::new(path.clone())
            .begin(&identity("sweep"))
            .unwrap();

        let survivors = FileInFlightRecord::new(path).take_survivors().unwrap();

        assert_eq!(survivors, [identity("sweep")]);
    }

    #[test]
    fn a_pass_that_ended_leaves_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("in-flight.json");
        let record = FileInFlightRecord::new(path.clone());
        record.begin(&identity("sweep")).unwrap();
        record.end(&identity("sweep")).unwrap();

        assert_eq!(record.take_survivors().unwrap(), []);
        assert!(!path.exists());
    }

    #[test]
    fn concurrent_counts_survive_restart_until_the_final_invocation_ends() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("in-flight.json");
        let record = FileInFlightRecord::new(path.clone());
        let pass = identity("concurrent");
        record.begin(&pass).unwrap();
        record.begin(&pass).unwrap();
        record.end(&pass).unwrap();
        let retained = std::fs::read(&path).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&retained).unwrap()[0]["count"],
            "1"
        );
        let restarted_path = directory.path().join("restart-copy.json");
        std::fs::write(&restarted_path, &retained).unwrap();
        assert_eq!(
            FileInFlightRecord::new(restarted_path)
                .take_survivors()
                .unwrap(),
            std::slice::from_ref(&pass)
        );
        record.end(&pass).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn shipped_singleton_markers_and_typed_count_refusals_preserve_protection() {
        use precision_pass_host::InvocationCountError;
        use std::error::Error;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("in-flight.json");
        let pass = identity("sweep");
        let record = FileInFlightRecord::new(path.clone());
        std::fs::write(&path, br#"[{"origin":"built-in","name":"sweep"}]"#).unwrap();
        record.begin(&pass).unwrap();
        record.end(&pass).unwrap();
        assert_eq!(
            record.take_survivors().unwrap(),
            std::slice::from_ref(&pass)
        );
        let maximum = format!(
            r#"[{{"origin":"built-in","name":"sweep","count":"{}"}}]"#,
            u64::MAX
        );
        std::fs::write(&path, maximum.as_bytes()).unwrap();
        let error = record.begin(&pass).unwrap_err();
        assert_eq!(
            error
                .source()
                .unwrap()
                .downcast_ref::<InvocationCountError>(),
            Some(&InvocationCountError::Overflow { current: u64::MAX })
        );
        assert_eq!(std::fs::read(&path).unwrap(), maximum.as_bytes());
    }

    #[test]
    fn the_survivors_are_forgotten_once_taken() {
        let directory = tempfile::tempdir().unwrap();
        let record = FileInFlightRecord::new(directory.path().join("in-flight.json"));
        record.begin(&identity("sweep")).unwrap();

        assert_eq!(record.take_survivors().unwrap().len(), 1);
        assert_eq!(record.take_survivors().unwrap(), []);
    }

    #[test]
    fn several_passes_in_flight_are_all_recorded() {
        let directory = tempfile::tempdir().unwrap();
        let record = FileInFlightRecord::new(directory.path().join("in-flight.json"));
        record.begin(&identity("a")).unwrap();
        record.begin(&identity("b")).unwrap();
        record.end(&identity("a")).unwrap();

        assert_eq!(record.take_survivors().unwrap(), [identity("b")]);
    }

    #[test]
    fn a_file_that_is_not_ours_is_reported_and_not_replaced_by_a_guess() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("in-flight.json");
        std::fs::write(&path, b"not json").unwrap();

        let survivors = FileInFlightRecord::new(path).take_survivors();

        assert!(survivors.is_err());
    }

    #[test]
    fn a_count_written_as_a_json_number_is_read_as_its_pass() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("in-flight.json");
        let record = FileInFlightRecord::new(path.clone());
        record.begin(&identity("sweep")).unwrap();
        let text_count = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text_count.replace(r#""count":"1""#, r#""count":1"#)).unwrap();

        assert_eq!(record.take_survivors().unwrap(), [identity("sweep")]);
    }

    #[test]
    fn the_next_write_rewrites_a_numeric_count_as_text() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("in-flight.json");
        let record = FileInFlightRecord::new(path.clone());
        record.begin(&identity("sweep")).unwrap();
        let text_count = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text_count.replace(r#""count":"1""#, r#""count":1"#)).unwrap();

        record.begin(&identity("sweep")).unwrap();

        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains(r#""count":"2""#)
        );
    }

    #[test]
    fn a_count_beyond_64_bits_is_refused_naming_the_file_and_the_field() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("in-flight.json");
        std::fs::write(
            &path,
            r#"[{"origin":"built-in","name":"sweep","count":18446744073709551616}]"#,
        )
        .unwrap();

        let error = FileInFlightRecord::new(path.clone()).read().unwrap_err();

        assert!(matches!(
            error
                .get_ref()
                .and_then(|source| source.downcast_ref::<FileInFlightError>()),
            Some(FileInFlightError::Unreadable { path: named, field, .. })
                if *named == path && field == "[0].count"
        ));
    }

    /// A pull can put a link where the local state stood, or in it, while a session is open.
    #[test]
    fn a_link_put_at_the_local_state_during_a_session_is_read_and_written_by_nothing() {
        for linked_file in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let outside = tempfile::tempdir().unwrap();
            let state = root.path().join(".precision");
            std::fs::create_dir(&state).unwrap();
            let record = FileInFlightRecord::new(state.join("in-flight.json"));
            record.begin(&identity("sweep")).unwrap();

            let target = outside.path().join("in-flight.json");
            std::fs::write(&target, "[]").unwrap();
            if linked_file {
                std::fs::remove_file(state.join("in-flight.json")).unwrap();
                link_file(&state.join("in-flight.json"), &target);
            } else {
                std::fs::remove_dir_all(&state).unwrap();
                link_folder(&state, outside.path());
            }

            record.begin(&identity("sweep")).unwrap_err();
            record.end(&identity("sweep")).unwrap_err();
            assert_eq!(std::fs::read(&target).unwrap(), b"[]", "{linked_file}");
        }
    }

    fn link_file(link: &std::path::Path, target: &std::path::Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(target, link).unwrap();
    }

    fn link_folder(link: &std::path::Path, target: &std::path::Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(target, link).unwrap();
    }
}
