//! Compare the complete read page of each native producer across two independent builds.

use precision_binary_model::InputIdentity;
use precision_contract::precision::analysis::v1::native_evidence_row::Row;
use precision_contract::precision::annotation::v1::analysis_read_selector::Query;

use super::{
    SELECTED_MINIMUM_STRING_CHARACTERS, assert_checkpoint, evidence_page, reconstruct_owners,
    select,
};
use crate::support::{BinaryProject, supplied_builds};

#[test]
#[ignore = "requires two independently produced native workspace bundles"]
fn two_builds_emit_identical_bytes_for_every_native_read_selector() {
    let directory = tempfile::tempdir().unwrap();
    let [(first, _), (second, _)] = supplied_builds(directory.path());
    let mut project = BinaryProject::with_executable(&first);

    // Both controls have one direct call. Only the first destination has a file mapping.
    let controls: [(&str, &[u8]); 2] = [
        ("mapped.exe", &[0xe8, 1, 0, 0, 0, 0xc3, 0xc3]),
        ("unmapped.exe", &[0xe8, 0, 0x10, 0, 0, 0xc3]),
    ];
    for (name, code) in controls {
        let input = project.load_image(name, &precision_fixtures::small_image_with_code(code));
        select(&project, &input, SELECTED_MINIMUM_STRING_CHARACTERS);
    }
    let head = project.git(&["rev-parse", "HEAD"]);
    let owners = reconstruct_owners(&project, controls.len());
    let before = certificate_pages(&project, &owners);
    assert_checkpoint(&project, &head);

    project.set_executable(&second);
    assert_eq!(reconstruct_owners(&project, controls.len()), owners);
    assert_eq!(certificate_pages(&project, &owners), before);
    assert_checkpoint(&project, &head);
    assert_eq!(project.git(&["fsck", "--full", "--strict"]), "");
}

fn certificate_pages(project: &BinaryProject, owners: &[String]) -> Vec<Vec<u8>> {
    let mut mapped = false;
    let mut unmapped = false;
    let mut pages = Vec::new();
    for namespace in owners {
        let (bytes, response) = evidence_page(project, namespace, "read");
        let mut enumeration = false;
        for row in response.rows {
            let Some(Row::Read(read)) = row.row else {
                panic!("read page contains another evidence kind");
            };
            assert!(read.witness.parse::<InputIdentity>().is_ok());
            match read.selector.query.as_ref().unwrap() {
                Query::Fact(_) => mapped = true,
                Query::Enumeration(_) => enumeration = true,
                Query::Unmapped(_) => unmapped = true,
                other => panic!("cover the new native selector {other:?}"),
            }
        }
        assert!(enumeration);
        pages.push(bytes);
    }
    assert!(
        mapped && unmapped,
        "both lookup outcomes must actually be observed"
    );
    pages
}
