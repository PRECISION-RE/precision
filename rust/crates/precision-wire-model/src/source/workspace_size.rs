use crate::ProjectionError;

/// Adds concrete workspace sizes without losing an overflow.
///
/// # Errors
/// The sum cannot be represented by the account.
pub const fn checked_workspace_size(
    initial: u64,
    components: &[usize],
) -> Result<u64, ProjectionError> {
    let mut total = initial;
    let mut remaining = components;
    while let [component, rest @ ..] = remaining {
        let component = *component;
        if (component as u128) > (u64::MAX as u128) {
            return Err(ProjectionError::WorkspaceSizeOverflow);
        }
        let Some(sum) = total.checked_add(component as u64) else {
            return Err(ProjectionError::WorkspaceSizeOverflow);
        };
        total = sum;
        remaining = rest;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::checked_workspace_size;
    use crate::ProjectionError;

    #[test]
    fn workspace_size_arithmetic_rejects_overflow() {
        const VALID: Result<u64, ProjectionError> = checked_workspace_size(3, &[4, 5]);
        const OVERFLOW: Result<u64, ProjectionError> = checked_workspace_size(u64::MAX, &[1]);
        assert_eq!(VALID, Ok(12));
        assert!(matches!(
            OVERFLOW,
            Err(ProjectionError::WorkspaceSizeOverflow)
        ));
        assert!(matches!(
            checked_workspace_size(u64::MAX, &[1]),
            Err(ProjectionError::WorkspaceSizeOverflow)
        ));
        assert_eq!(checked_workspace_size(u64::MAX - 1, &[1]), Ok(u64::MAX));
    }
}
