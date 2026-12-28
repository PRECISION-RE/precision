use super::EnclosingFault;

/// The index of the earlier record that `level` encloses, or `None` at the layout's terminal.
///
/// # Errors
/// [`EnclosingFault::Negative`] for a negative level other than the terminal.
/// [`EnclosingFault::NotEarlier`] for a level that is not below the record `index`.
pub fn enclosing_parent(
    index: u32,
    level: i32,
    terminal: i32,
) -> Result<Option<u32>, EnclosingFault> {
    if level == terminal {
        return Ok(None);
    }
    let parent = u32::try_from(level).map_err(|_| EnclosingFault::Negative(level))?;
    if parent >= index {
        return Err(EnclosingFault::NotEarlier { enclosing: parent });
    }
    Ok(Some(parent))
}
