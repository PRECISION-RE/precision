//! One folder chosen for the daemons of several projects: a client reaches the daemon of its own project.

use std::path::Path;

use precision_transport::{EndpointClient, EndpointDirectory, TransportError};

use crate::constants::RESTARTED_SEQUENCE;
use crate::support::{JOURNAL_SEQUENCE, RunningDaemon, journal_sequence, private_directory};

#[tokio::test]
async fn two_projects_of_one_chosen_folder_are_served_at_once_each_by_its_own_daemon() {
    let folder = private_directory();
    let projects = [(); 3].map(|()| tempfile::tempdir().unwrap());
    let in_folder = |project: &Path| EndpointDirectory::chosen(folder.path(), project).unwrap();
    let [first, second, unserved] = projects.each_ref().map(|project| in_folder(project.path()));

    let first_daemon = RunningDaemon::start_in(&first);
    let second_daemon = RunningDaemon::start_answering_in(&second, RESTARTED_SEQUENCE);

    for (directory, sequence) in [(&first, JOURNAL_SEQUENCE), (&second, RESTARTED_SEQUENCE)] {
        let transport = EndpointClient::connect(directory).await.unwrap();
        assert_eq!(journal_sequence(transport).await, Some(sequence));
    }
    let refused = EndpointClient::connect(&unserved).await.unwrap_err();
    assert!(
        matches!(refused, TransportError::NoDaemon { .. }),
        "{refused:?}"
    );
    first_daemon.stop().await;
    second_daemon.stop().await;
}
