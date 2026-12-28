use buffa::Message;
use connectrpc::{ConnectError, ErrorCode};
use serde::Serialize;

use super::{ResponseEncoding, response_envelope::ResponseEnvelope};

#[cfg(test)]
mod tests;

/// Exact list contributions and codec envelope of one response shape.
#[derive(Debug)]
pub(crate) struct ResponseMeasure {
    pub(crate) encoding: ResponseEncoding,
    empty_bytes: u64,
    separator_bytes: u64,
}

impl ResponseMeasure {
    /// Establishes the codec baseline from an envelope with empty repeated fields.
    ///
    /// # Errors
    /// Codec serialization and length failures.
    #[cfg(test)]
    pub(crate) fn new<R: Message + Serialize>(
        encoding: ResponseEncoding,
        empty: &R,
    ) -> Result<Self, ConnectError> {
        Self::from_empty_length(encoding, encoding.length(empty)?)
    }

    /// Establishes an envelope from its already admitted authoritative codec length.
    ///
    /// # Errors
    /// Codec separator or original protobuf message-size failure.
    pub(crate) fn from_empty_length(
        encoding: ResponseEncoding,
        empty_bytes: u64,
    ) -> Result<Self, ConnectError> {
        if !encoding.is_json() {
            ResponseEncoding::checked_protobuf_length(empty_bytes)?;
        }
        let separator_bytes = ResponseEncoding::json_length(&["", ""])?
            - ResponseEncoding::json_length(&[""])?
            - ResponseEncoding::json_length(&"")?;
        Ok(Self {
            encoding,
            empty_bytes,
            separator_bytes,
        })
    }

    /// Fixed constructor state and cumulative workspace of its three separator traversals.
    pub(crate) fn construction_bytes() -> usize {
        const SEPARATOR_TRAVERSALS: usize = 3;
        size_of::<Self>()
            + size_of::<Result<Self, ConnectError>>()
            + SEPARATOR_TRAVERSALS * ResponseEncoding::json_state_bytes()
    }

    /// Authoritative encoded length of the original empty repeated-field envelope.
    pub(crate) const fn empty_length(&self) -> u64 {
        self.empty_bytes
    }

    /// One repeated value's bytes, including its protobuf field framing.
    /// The singleton keeps the baseline envelope and exactly one repeated value.
    ///
    /// # Errors
    /// Codec failures or a singleton shorter than its baseline.
    pub(crate) fn contribution<W: Serialize, R: Message + Serialize>(
        &self,
        item: &W,
        singleton: &R,
    ) -> Result<u64, ConnectError> {
        if self.encoding.is_json() {
            ResponseEncoding::json_length(item)
        } else {
            Self::repeated_contribution(self.encoding.length(singleton)?, self.empty_bytes)
        }
    }

    /// Encoded singleton contribution relative to its same-shape empty envelope.
    ///
    /// # Errors
    /// A singleton shorter than its baseline.
    pub(crate) fn repeated_contribution(singleton: u64, empty: u64) -> Result<u64, ConnectError> {
        singleton.checked_sub(empty).ok_or_else(invalid_measure)
    }

    /// Replaces one present nested message's measured payload without changing its field or presence.
    /// Each enclosing message is composed separately with its actual previous and replacement lengths.
    ///
    /// # Errors
    /// Inconsistent length arithmetic or the original protobuf message-size refusal.
    pub(crate) fn replace_present_message(
        &self,
        parent: u64,
        previous: u64,
        replacement: u64,
    ) -> Result<u64, ConnectError> {
        let bytes = parent
            .checked_sub(previous)
            .and_then(|bytes| bytes.checked_add(replacement))
            .ok_or_else(invalid_measure)?;
        if self.encoding.is_json() {
            return Ok(bytes);
        }
        ResponseEncoding::checked_protobuf_length(previous)?;
        ResponseEncoding::checked_protobuf_length(replacement)?;
        let bytes = bytes
            .checked_sub(buffa::encoding::varint_len(previous) as u64)
            .and_then(|bytes| bytes.checked_add(buffa::encoding::varint_len(replacement) as u64))
            .ok_or_else(invalid_measure)?;
        ResponseEncoding::checked_protobuf_length(bytes)
    }

    /// Adds one absent message field using its otherwise empty same-type singleton.
    /// The JSON envelopes are objects.
    ///
    /// # Errors
    /// Inconsistent framing arithmetic or the original protobuf message-size refusal.
    pub(crate) fn add_absent_message(
        &self,
        parent: u64,
        singleton: u64,
        empty: u64,
        previous_payload: u64,
        replacement_payload: u64,
    ) -> Result<u64, ConnectError> {
        if parent < empty {
            return Err(invalid_measure());
        }
        let contribution = Self::repeated_contribution(singleton, empty)?;
        let with_field = parent
            .checked_add(contribution)
            .and_then(|bytes| {
                if self.encoding.is_json() && parent != empty {
                    bytes.checked_add(self.separator_bytes)
                } else {
                    Some(bytes)
                }
            })
            .ok_or_else(invalid_measure)?;
        self.replace_present_message(with_field, previous_payload, replacement_payload)
    }

    /// Complete envelope plus repeated fields identified by JSON name, count and payload bytes.
    /// Each field occurs once; the envelope contains no repeated payload values.
    ///
    /// # Errors
    /// Codec failures, a non-object envelope or inconsistent length arithmetic.
    pub(crate) fn length<R: Message + Serialize>(
        &self,
        empty: &R,
        arrays: &[(&str, usize, u64)],
    ) -> Result<u64, ConnectError> {
        self.length_with_cache(empty, arrays, &mut buffa::SizeCache::new())
    }

    /// Complete repeated-field envelope through the caller's admitted protobuf workspace.
    ///
    /// # Errors
    /// Codec serialization, shape or checked-length refusal.
    pub(crate) fn length_with_cache<R: Message + Serialize>(
        &self,
        empty: &R,
        arrays: &[(&str, usize, u64)],
        cache: &mut buffa::SizeCache,
    ) -> Result<u64, ConnectError> {
        cache.clear();
        if !self.encoding.is_json() {
            return arrays.iter().try_fold(
                self.encoding.length_with_cache(empty, cache)?,
                |bytes, (_, _, payload)| bytes.checked_add(*payload).ok_or_else(invalid_measure),
            );
        }
        let mut bytes = ResponseEncoding::json_length(&ResponseEnvelope {
            envelope: empty,
            arrays,
        })?;
        for (_, count, payload) in arrays {
            if *count != 0 {
                bytes = bytes
                    .checked_add(*payload)
                    .and_then(|bytes| {
                        bytes.checked_add(
                            u64::try_from(count - 1)
                                .unwrap_or(u64::MAX)
                                .saturating_mul(self.separator_bytes),
                        )
                    })
                    .ok_or_else(invalid_measure)?;
            }
        }
        Ok(bytes)
    }

    /// Checks the complete actual encoding against its admitted measurement.
    ///
    /// # Errors
    /// Codec failure or a different actual byte count.
    #[cfg(test)]
    pub(crate) fn verify<R: Message + Serialize>(
        &self,
        response: &R,
        expected: u64,
    ) -> Result<(), ConnectError> {
        Self::verify_length(self.encoding.length(response)?, expected)
    }

    /// Checks an independently admitted response measurement.
    pub(crate) fn verify_length(actual: u64, expected: u64) -> Result<(), ConnectError> {
        if actual != expected {
            return Err(invalid_measure());
        }
        Ok(())
    }
}

fn invalid_measure() -> ConnectError {
    ConnectError::new(ErrorCode::Internal, "response wire length is inconsistent")
}
