//! The three outcomes a client meets when the project is held by another process are distinct typed errors.

use precision_transport::{
    AccountId, EndpointClient, EndpointDirectory, EndpointName, EndpointRecord, TransportError,
};

use crate::support::{endpoint_in, record_folder};

/// An account other than the one the tests run as.
const OTHER_ACCOUNT: &str = "S-1-5-21-1-2-3-4242";

#[tokio::test]
async fn no_published_endpoint_means_no_daemon() {
    let directory = crate::support::private_directory();

    let error = EndpointClient::connect(&endpoint_in(directory.path()))
        .await
        .unwrap_err();

    assert!(
        matches!(error, TransportError::NoDaemon { .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_daemon_of_another_account_is_a_lock_held_by_another_account() {
    let directory = crate::support::private_directory();
    EndpointRecord::new(
        EndpointName::generate().unwrap(),
        AccountId::parse(OTHER_ACCOUNT).unwrap(),
        1,
    )
    .unwrap()
    .publish(&record_folder(directory.path()))
    .unwrap();

    let error = EndpointClient::connect(&endpoint_in(directory.path()))
        .await
        .unwrap_err();

    assert!(
        matches!(error, TransportError::LockHeldByAnotherAccount),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_published_endpoint_nobody_answers_at_is_unreachable() {
    let directory = crate::support::private_directory();
    EndpointRecord::new(
        EndpointName::generate().unwrap(),
        AccountId::current().unwrap(),
        1,
    )
    .unwrap()
    .publish(&record_folder(directory.path()))
    .unwrap();

    let error = EndpointClient::connect(&endpoint_in(directory.path()))
        .await
        .unwrap_err();

    assert!(
        matches!(error, TransportError::EndpointUnreachable { .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_record_planted_in_the_project_tree_is_never_read() {
    let project = tempfile::tempdir().unwrap();
    let planted = project.path().join(".precision").join("endpoint");
    std::fs::create_dir_all(&planted).unwrap();
    EndpointRecord::new(
        EndpointName::generate().unwrap(),
        AccountId::current().unwrap(),
        1,
    )
    .unwrap()
    .publish(&planted)
    .unwrap();
    let directory = EndpointDirectory::of_project(project.path()).unwrap();

    let error = EndpointClient::connect(&directory).await.unwrap_err();

    assert!(
        matches!(error, TransportError::NoDaemon { .. }),
        "a client of the project reads the private location only: {error:?}"
    );
    assert!(!directory.path().starts_with(project.path()));
}

#[tokio::test]
async fn a_record_that_names_a_place_outside_the_endpoint_directory_is_refused() {
    let directory = crate::support::private_directory();
    let folder = record_folder(directory.path());
    // The content is replaced in a record that was published, which keeps the access list of a record.
    EndpointRecord::new(
        EndpointName::generate().unwrap(),
        AccountId::current().unwrap(),
        1,
    )
    .unwrap()
    .publish(&folder)
    .unwrap();
    std::fs::write(
        EndpointRecord::path_in(&folder),
        format!(
            r#"{{"name":"precision-../../elsewhere","nonce":"{}","account":"uid:1","process":1}}"#,
            "a".repeat(64)
        ),
    )
    .unwrap();

    let error = EndpointClient::connect(&endpoint_in(directory.path()))
        .await
        .unwrap_err();

    assert!(
        matches!(error, TransportError::RecordNotJson { .. }),
        "{error:?}"
    );
}

/// Another account that can enter the directory could have written the record.
#[cfg(unix)]
#[tokio::test]
async fn a_record_in_a_directory_others_can_enter_is_not_read() {
    use std::os::unix::fs::PermissionsExt;

    let chosen = crate::support::private_directory();
    let of_project = record_folder(chosen.path());
    EndpointRecord::new(
        EndpointName::generate().unwrap(),
        AccountId::current().unwrap(),
        1,
    )
    .unwrap()
    .publish(&of_project)
    .unwrap();

    for entered in [chosen.path(), of_project.as_path()] {
        let opened = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(entered, opened).unwrap();

        let error = EndpointClient::connect(&endpoint_in(chosen.path()))
            .await
            .unwrap_err();

        assert!(
            matches!(&error, TransportError::DirectoryNotPrivate { path } if path == entered),
            "{error:?}"
        );
        let closed = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(entered, closed).unwrap();
    }
}
