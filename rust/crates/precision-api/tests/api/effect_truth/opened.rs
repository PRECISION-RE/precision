use std::sync::Arc;

use precision_api::Api;
use precision_fixtures::ProjectDirectory;
use precision_operations::{Operations, OperationsConfig};
use precision_project::{OpenAuthority, OpenOptions, OpenOutcome, Project};
use precision_store_redb::RedbStore;
use precision_transport::LocalTransport;
use precision_version_control::CommitIdentity;
use precision_version_control_gix::GixVersionControl;

use super::recording_store::RecordingStore;
use crate::support::attested_native_parts;

type WatchedApi = Api<RecordingStore<RedbStore>, GixVersionControl>;

/// A project opened over a watched store, using the product record of running passes.
pub(super) struct Opened {
    pub(super) api: WatchedApi,
    pub(super) transport: LocalTransport,
}

pub(super) fn open(directory: &ProjectDirectory) -> Opened {
    let options = OpenOptions::builder()
        .create(true)
        .identity(CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap())
        .build();
    let connector = GixVersionControl::open(directory.root()).unwrap();
    let authority = OpenAuthority::new(&options)
        .unwrap()
        .continue_value()
        .expect("test opening authority prepared");
    let memory = authority.memory();
    let std::ops::ControlFlow::Continue(OpenOutcome::Opened { project, .. }) =
        Project::<RecordingStore<RedbStore>, GixVersionControl>::open(
            directory.root(),
            connector,
            options,
            &memory,
            &|| authority.checkpoint(),
        )
        .unwrap()
    else {
        panic!("the project must open");
    };
    let std::ops::ControlFlow::Continue(operations) = Operations::builder()
        .project(*project)
        .parts(attested_native_parts())
        .config(OperationsConfig::builder().build())
        .context(authority.context())
        .build()
        .unwrap()
    else {
        panic!("the operations construction stopped");
    };
    let api = Api::new(Arc::new(operations));
    let transport = LocalTransport::in_process(api.service());
    Opened { api, transport }
}
