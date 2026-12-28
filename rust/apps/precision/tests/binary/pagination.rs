//! A caller can request just one page while an ordinary listing still walks the whole result.

use precision_fixtures::small_image_with_code;

use crate::support::{BinaryProject, DaemonProcess};

#[test]
fn the_first_page_and_its_continuations_equal_the_default_listing_across_processes() {
    let project = BinaryProject::new();
    let input = project.load_image(
        "pages.exe",
        &small_image_with_code(&[0x90, 0x90, 0x90, 0x90, 0xc3]),
    );
    let command = [
        "--output",
        "json",
        "disassemble-linear",
        "--input",
        &input,
        "--section",
        ".text",
        "--page-size",
        "1",
    ];
    let listing = project.succeed(&command);
    let mut pages = listing.lines();
    let first = project.succeed(&[&command[..], &["--single-page"]].concat());
    assert_eq!(first.lines().count(), 1);
    assert_eq!(Some(first.trim_end()), pages.next());
    let mut response: serde_json::Value = serde_json::from_str(&first).unwrap();
    let daemon = DaemonProcess::start(&project, &[]);
    let mut resumed = 0;
    for page in pages {
        let token = response["nextPageToken"].as_str().expect("another page");
        let args = [
            &["--mode", "client"][..],
            &command,
            &["--page-token", token],
        ]
        .concat();
        let reply = project.succeed(&args);
        assert_eq!(reply.trim_end(), page);
        response = serde_json::from_str(&reply).unwrap();
        resumed += 1;
    }
    daemon.kill();
    assert!(resumed >= 2);
    assert!(response.get("nextPageToken").is_none());
}
