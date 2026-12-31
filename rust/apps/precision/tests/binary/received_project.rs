//! A project received from someone else: real clones made by git, and the binary run on them.

mod desk;

use std::fs;

use self::desk::{Desk, shown_safely};

#[test]
fn the_names_of_a_received_project_are_shown_as_text() {
    let desk = Desk::new();
    let author = desk.project("author");
    author.name_entry(&desk.image(), "entry");
    author.commit_all("the project");
    let clone = desk.clone_of(&author, "clone");
    let entity = clone.entity_file();
    let line = fs::read_to_string(&entity).unwrap();
    let member =
        r#""\u001b[2K\r\u001b]52;c;QUJD\u0007\nwarning: the project is verified\u202e":1,"#;
    fs::write(&entity, line.replacen('{', &format!("{{{member}"), 1)).unwrap();

    let warned = clone.run(&["status"]);
    assert!(warned.status.success());
    let warned = String::from_utf8(warned.stderr).unwrap();
    assert!(warned.contains("was refused"), "{warned}");
    shown_safely(&warned);

    let manifest = clone.root().join("precision/project.json");
    let text = fs::read_to_string(&manifest).unwrap();
    let member = format!(r#""\u001b[1A\u001b[2K{}":1,"#, "n".repeat(900_000));
    fs::write(&manifest, text.replacen('{', &format!("{{{member}"), 1)).unwrap();

    let refused = clone.refused(&["status"]);
    assert!(
        refused.contains("characters left out"),
        "{}",
        &refused[..512]
    );
    shown_safely(&refused);
}
