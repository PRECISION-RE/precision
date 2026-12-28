use std::{convert::Infallible, error::Error, ops::ControlFlow};

use precision_wire_model::{
    Projection, ProjectionVisitError, WireText, projection_checkpoint, try_visit_characters,
};
use sha2::{Digest, Sha256};

use super::error::IdentityTextError;

/// Live counters, scalar-processing phase and checked character result.
pub(crate) const CHARACTER_IDENTITY_BYTES: u64 = {
    let counters = size_of::<usize>() * 2;
    let checking = size_of::<usize>();
    let writing = char::MAX_LEN_UTF8;
    let phase = if checking > writing {
        checking
    } else {
        writing
    };
    (counters
        + size_of::<char>()
        + phase
        + size_of::<Result<Projection, ProjectionVisitError<IdentityTextError>>>()) as u64
};

/// Decoded UTF-8 bytes of one typed identity text field.
pub(crate) trait IdentityText {
    /// Original decoded-text refusal.
    type Error: Error + 'static;
    /// Stop a traversal can report, uninhabited for owned text.
    type Stop;

    /// Complete decoded byte length.
    fn utf8_len(&self) -> Result<ControlFlow<Self::Stop, usize>, Self::Error>;
    /// Appends decoded bytes or preserves their first traversal refusal.
    ///
    /// # Errors
    /// Original character traversal or decoded-length refusal.
    fn append_utf8(self, digest: &mut Sha256) -> Result<ControlFlow<Self::Stop>, Self::Error>;
}

impl IdentityText for &str {
    type Error = Infallible;
    type Stop = Infallible;

    fn utf8_len(&self) -> Result<ControlFlow<Infallible, usize>, Self::Error> {
        Ok(ControlFlow::Continue(self.len()))
    }

    fn append_utf8(self, digest: &mut Sha256) -> Result<ControlFlow<Infallible>, Self::Error> {
        digest.update(self.as_bytes());
        Ok(ControlFlow::Continue(()))
    }
}

impl IdentityText for WireText<'_> {
    type Error = IdentityTextError;
    type Stop = ();

    fn utf8_len(&self) -> Result<ControlFlow<(), usize>, Self::Error> {
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let length = (*self).utf8_len();
        Ok(projection_checkpoint()?.map_continue(|()| length))
    }

    fn append_utf8(self, digest: &mut Sha256) -> Result<ControlFlow<()>, Self::Error> {
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let characters = match self {
            WireText::Utf8(text) => {
                digest.update(text.as_bytes());
                return Ok(ControlFlow::Continue(()));
            }
            WireText::Characters(characters) => characters,
        };
        let declared_bytes = characters.utf8_len();
        let mut actual_bytes = 0_usize;
        let projected = try_visit_characters(characters, &mut |character| {
            let observed_bytes =
                actual_bytes
                    .checked_add(character.len_utf8())
                    .ok_or_else(|| IdentityTextError::LengthOverflow {
                        previous_bytes: actual_bytes,
                        scalar_bytes: character.len_utf8(),
                    })?;
            if observed_bytes > declared_bytes {
                return Err(IdentityTextError::LengthExceeded {
                    declared_bytes,
                    observed_bytes,
                });
            }
            actual_bytes = observed_bytes;
            let mut bytes = [0; char::MAX_LEN_UTF8];
            digest.update(character.encode_utf8(&mut bytes).as_bytes());
            Ok(ControlFlow::Continue(()))
        })
        .map_err(|failure| match failure {
            ProjectionVisitError::Visitor { source } => source,
            ProjectionVisitError::Projection { source } => IdentityTextError::Projection(source),
        })?;
        if projected == Projection::Stopped {
            return Ok(ControlFlow::Break(()));
        }
        if actual_bytes != declared_bytes {
            return Err(IdentityTextError::LengthMismatch {
                declared_bytes,
                actual_bytes,
            });
        }
        Ok(ControlFlow::Continue(()))
    }
}
