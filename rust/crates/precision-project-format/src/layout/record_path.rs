use std::fmt::Display;

use crate::constants::{JSON_LINES_FILE_EXTENSION, PATH_SEPARATOR};

pub(crate) fn record_path(directory: &[&str], identity: impl Display) -> String {
    let prefix = directory.join(&PATH_SEPARATOR.to_string());
    format!("{prefix}{PATH_SEPARATOR}{identity}.{JSON_LINES_FILE_EXTENSION}")
}

pub(crate) fn has_record_prefix(relative: &str, directory: &[&str]) -> bool {
    relative
        .split(PATH_SEPARATOR)
        .take(directory.len())
        .eq(directory.iter().copied())
}

pub(crate) fn parse_record_path<'a, E>(
    relative: &'a str,
    directory: &[&str],
    invalid_path: impl FnOnce(&str) -> E,
    invalid_extension: impl FnOnce(&str) -> E,
) -> Result<(&'a str, &'a str), E> {
    if !has_record_prefix(relative, directory) {
        return Err(invalid_path(relative));
    }
    let mut parts = relative.split(PATH_SEPARATOR).skip(directory.len());
    let (Some(file), None) = (parts.next(), parts.next()) else {
        return Err(invalid_path(relative));
    };
    let extension = format!(".{JSON_LINES_FILE_EXTENSION}");
    let identity = file
        .strip_suffix(extension.as_str())
        .ok_or_else(|| invalid_extension(file))?;
    Ok((file, identity))
}
