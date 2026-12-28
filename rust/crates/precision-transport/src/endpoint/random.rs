use crate::error::TransportError;

/// `count` random bytes from the system, as lowercase hexadecimal.
///
/// # Errors
///
/// [`TransportError::Random`] when the system gives no random bytes.
pub(crate) fn random_hex(count: usize) -> Result<String, TransportError> {
    let mut bytes = vec![0_u8; count];
    getrandom::fill(&mut bytes).map_err(TransportError::Random)?;
    Ok(base16ct::lower::encode_string(&bytes))
}

#[cfg(test)]
mod tests {
    use super::random_hex;

    #[test]
    fn two_draws_differ_and_have_the_length_asked_for() {
        let first = random_hex(16).unwrap();
        let second = random_hex(16).unwrap();

        assert_eq!(first.len(), 32);
        assert_ne!(first, second);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
    }
}
