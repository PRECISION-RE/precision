use std::ops::ControlFlow;

use gix::bstr::BStr;
use gix::objs::tree::EntryRef;
use gix::traverse::tree::{Recorder, Visit, visit::Action};
use precision_version_control::{HistoricalProjectFile, RevisionId, VersionControlError};

use crate::constants::PROJECT_DIRECTORY;
use crate::project_tree::{is_project_component, is_project_path};
use crate::repository::GixVersionControl;

pub(super) struct ProjectTreeVisitor<'a> {
    paths: Recorder,
    revision: &'a RevisionId,
    visit: &'a mut dyn FnMut(&HistoricalProjectFile) -> ControlFlow<()>,
    pub(super) completion: ControlFlow<()>,
    pub(super) error: Option<VersionControlError>,
}

impl<'a> ProjectTreeVisitor<'a> {
    pub(super) fn new(
        revision: &'a RevisionId,
        visit: &'a mut dyn FnMut(&HistoricalProjectFile) -> ControlFlow<()>,
    ) -> Self {
        Self {
            paths: Recorder::default(),
            revision,
            visit,
            completion: ControlFlow::Continue(()),
            error: None,
        }
    }

    fn path(&self, entry: &EntryRef<'_>) -> Result<String, VersionControlError> {
        let mut bytes = PROJECT_DIRECTORY.as_bytes().to_vec();
        bytes.push(b'/');
        bytes.extend_from_slice(self.paths.path());
        let path = std::str::from_utf8(&bytes).map_err(|source| {
            VersionControlError::HistoricalPathEncoding {
                revision: self.revision.clone(),
                path: bytes.clone(),
                source,
            }
        })?;
        let component = std::str::from_utf8(entry.filename).map_err(|source| {
            VersionControlError::HistoricalPathEncoding {
                revision: self.revision.clone(),
                path: bytes.clone(),
                source,
            }
        })?;
        if !is_project_component(component) || !is_project_path(path) {
            return Err(VersionControlError::HistoricalPathRefused {
                path: path.to_owned(),
            });
        }
        Ok(path.to_owned())
    }

    fn file(&self, entry: &EntryRef<'_>) -> Result<HistoricalProjectFile, VersionControlError> {
        let path = self.path(entry)?;
        if !entry.mode.is_blob() {
            return Err(VersionControlError::HistoricalFileKind {
                revision: self.revision.clone(),
                path,
                mode: u32::from(entry.mode.value()),
            });
        }
        Ok(HistoricalProjectFile::builder()
            .path(path)
            .blob(GixVersionControl::revision(entry.oid.to_owned())?)
            .build())
    }
}

impl Visit for ProjectTreeVisitor<'_> {
    fn pop_back_tracked_path_and_set_current(&mut self) {
        self.paths.pop_back_tracked_path_and_set_current();
    }

    fn pop_front_tracked_path_and_set_current(&mut self) {
        self.paths.pop_front_tracked_path_and_set_current();
    }

    fn push_back_tracked_path_component(&mut self, component: &BStr) {
        self.paths.push_back_tracked_path_component(component);
    }

    fn push_path_component(&mut self, component: &BStr) {
        self.paths.push_path_component(component);
    }

    fn pop_path_component(&mut self) {
        self.paths.pop_path_component();
    }

    fn visit_tree(&mut self, entry: &EntryRef<'_>) -> Action {
        match self.path(entry) {
            Ok(_) => ControlFlow::Continue(true),
            Err(error) => {
                self.error = Some(error);
                ControlFlow::Break(())
            }
        }
    }

    fn visit_nontree(&mut self, entry: &EntryRef<'_>) -> Action {
        match self.file(entry) {
            Ok(file) => {
                self.completion = (self.visit)(&file);
                self.completion.map_continue(|()| true)
            }
            Err(error) => {
                self.error = Some(error);
                ControlFlow::Break(())
            }
        }
    }
}
