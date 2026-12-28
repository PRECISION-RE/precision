use super::constants::INTEGERS_PER_TOKEN;
use super::error::TokenError;
use super::semantic_token::SemanticToken;

/// Encodes `tokens` in the relative form of LSP 3.18: five integers per token, the line and the start column
/// relative to the token before it, then the length, the type and the modifiers.
///
/// The start column is relative to the previous token only when both sit on one line.
///
/// # Errors
///
/// [`TokenError::OutOfOrder`] when a token sits before its predecessor, [`TokenError::Overlapping`] when it starts
/// inside it.
pub fn encode_relative(tokens: &[SemanticToken]) -> Result<Vec<u32>, TokenError> {
    let mut integers = Vec::with_capacity(tokens.len().saturating_mul(INTEGERS_PER_TOKEN));
    let mut previous: Option<&SemanticToken> = None;
    for (index, token) in tokens.iter().enumerate() {
        let (delta_line, delta_start) = match previous {
            None => (token.line, token.start),
            Some(before) => {
                let delta_line = token
                    .line
                    .checked_sub(before.line)
                    .ok_or(TokenError::OutOfOrder { index })?;
                if delta_line == 0 {
                    let delta_start = token
                        .start
                        .checked_sub(before.start)
                        .ok_or(TokenError::OutOfOrder { index })?;
                    if delta_start < before.length || delta_start == 0 {
                        return Err(TokenError::Overlapping { index });
                    }
                    (0, delta_start)
                } else {
                    (delta_line, token.start)
                }
            }
        };
        integers.extend([
            delta_line,
            delta_start,
            token.length,
            token.token_type,
            token.modifiers,
        ]);
        previous = Some(token);
    }
    Ok(integers)
}

/// Decodes data in the relative form of LSP 3.18 back to tokens at absolute positions.
///
/// # Errors
///
/// [`TokenError::IncompleteToken`] when the data are not a whole number of tokens,
/// [`TokenError::PositionOverflow`] when a position exceeds 32 bits.
pub fn decode_relative(data: &[u32]) -> Result<Vec<SemanticToken>, TokenError> {
    let (chunks, rest) = data.as_chunks::<INTEGERS_PER_TOKEN>();
    if !rest.is_empty() {
        return Err(TokenError::IncompleteToken { length: data.len() });
    }
    let mut tokens = Vec::with_capacity(chunks.len());
    let mut line = 0_u32;
    let mut start = 0_u32;
    for (index, [delta_line, delta_start, length, token_type, modifiers]) in
        chunks.iter().enumerate()
    {
        line = line
            .checked_add(*delta_line)
            .ok_or(TokenError::PositionOverflow { index })?;
        start = if *delta_line == 0 {
            start
                .checked_add(*delta_start)
                .ok_or(TokenError::PositionOverflow { index })?
        } else {
            *delta_start
        };
        tokens.push(SemanticToken {
            line,
            start,
            length: *length,
            token_type: *token_type,
            modifiers: *modifiers,
        });
    }
    Ok(tokens)
}
