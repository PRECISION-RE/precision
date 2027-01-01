//! A path as a line of the program names it: written out when the line holds it exactly, told in words otherwise.
//!
//! A name of a file system can be bytes that are no text, or hold characters that the terminal writes out as escapes.
//! Neither can be typed back, so the words say which entry it is, from the nearest folder that can be written.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use precision_visible_text::visible_on_one_line;

/// `path` as a line names it.
/// The words are `from the folder A, through: B, then in it C`, where each of `B` and `C` is a name, or
/// `the entry whose name reads B (it cannot be written exactly)`.
pub(crate) fn written(path: &Path) -> Cow<'_, str> {
    if let Some(text) = exactly(path.as_os_str().to_str()) {
        return Cow::Borrowed(text);
    }
    let mut folder = PathBuf::new();
    let mut components = path.components().peekable();
    while let Some(component) = components.peek() {
        let longer = folder.join(component);
        if exactly(longer.as_os_str().to_str()).is_none() {
            break;
        }
        folder = longer;
        components.next();
    }
    let names: Vec<String> = components
        .map(|component| {
            let name = component.as_os_str();
            exactly(name.to_str()).map_or_else(
                || {
                    format!(
                        "the entry whose name reads {} (it cannot be written exactly)",
                        name.to_string_lossy()
                    )
                },
                str::to_owned,
            )
        })
        .collect();
    let folder = exactly(folder.as_os_str().to_str())
        .filter(|folder| !folder.is_empty())
        .map_or_else(
            || "the current folder".to_owned(),
            |folder| format!("the folder {folder}"),
        );
    Cow::Owned(format!(
        "from {folder}, through: {}",
        names.join(", then in it ")
    ))
}

/// `text` when a line of the terminal shows it as it is, every character of it.
pub(crate) fn exactly(text: Option<&str>) -> Option<&str> {
    text.filter(|text| matches!(visible_on_one_line(text), Cow::Borrowed(_)))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::written;

    #[test]
    fn a_path_a_line_holds_exactly_is_written_as_it_is() {
        for path in [
            "work/caf\u{e9}/.precision",
            r"C:\work (2)\$(x)",
            "a \u{fffd}",
        ] {
            assert_eq!(written(Path::new(path)), path);
        }
    }

    #[test]
    fn a_name_the_terminal_would_write_out_is_told_from_the_folder_above_it() {
        let path: PathBuf = ["work", "a\u{202e}b", ".precision"].iter().collect();
        assert_eq!(
            written(&path),
            "from the folder work, through: the entry whose name reads a\u{202e}b (it cannot be written exactly), \
             then in it .precision"
        );
        assert_eq!(
            written(Path::new("a\nb")),
            "from the current folder, through: the entry whose name reads a\nb (it cannot be written exactly)"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_no_text_is_told_from_the_folder_above_it() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let path = Path::new("/work").join(OsStr::from_bytes(b"caf\xe9"));
        assert_eq!(
            written(&path),
            "from the folder /work, through: the entry whose name reads caf\u{fffd} (it cannot be written exactly)"
        );
    }
}
