use std::fmt::{self, Display};

use serde::Serialize;

use super::canonical_sink::CanonicalSink;
use super::discard::Discard;
use super::error::Refusal;
use super::pass::Pass;
use super::shape::Shape;
use super::standing::Standing;
use super::value_serializer::ValueSerializer;
use crate::codec::{RecordError, write_canonical_json_character};

/// Lists of field names kept to be filled again, enough for the depth of a record.
const SPARE_NAME_LISTS: usize = 8;

/// Writes the canonical form of `record` to `sink`.
///
/// The record must serialize the same way every time, since an object can be serialized more than once.
///
/// # Errors
///
/// The refusals of [`crate::codec::encode_record`].
pub(in crate::codec) fn write_canonical<T, S>(record: &T, sink: &mut S) -> Result<(), RecordError>
where
    T: Serialize + ?Sized,
    S: CanonicalSink,
{
    Writer::new(sink)
        .value(record, Standing::Alone)
        .map_err(Refusal::into_record_error)
}

/// The refusals of [`write_canonical`] that concern an identity, which writes the integers of a generic value
/// with their own digits.
///
/// # Errors
///
/// The refusals of [`write_canonical`] but that of such an integer.
pub(in crate::codec) fn check_identity<T: Serialize + ?Sized>(
    identity: &T,
) -> Result<(), RecordError> {
    let mut discard = Discard;
    let mut writer = Writer::new(&mut discard);
    writer.generic_integers = GenericIntegers::Exact;
    writer
        .value(identity, Standing::Alone)
        .map_err(Refusal::into_record_error)
}

/// What a writer does with an integer of a generic value that is beyond the safe JSON number range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GenericIntegers {
    /// It is refused: a canonical number cannot hold it.
    Refused,
    /// It passes: what the writer writes is discarded, and the integer is written elsewhere with its digits.
    Exact,
}

/// Writer of the values of one record.
#[derive(Debug)]
pub(super) struct Writer<'sink, S> {
    sink: &'sink mut S,
    /// Emptied lists of field names, so that the objects of a record allocate none of their own.
    spare: Vec<Vec<&'static str>>,
    pub(super) generic_integers: GenericIntegers,
}

impl<'sink, S: CanonicalSink> Writer<'sink, S> {
    pub(super) const fn new(sink: &'sink mut S) -> Self {
        Self {
            sink,
            spare: Vec::new(),
            generic_integers: GenericIntegers::Refused,
        }
    }

    /// A writer of a value of this record into another sink.
    pub(super) const fn nested<'other, T: CanonicalSink>(
        &self,
        sink: &'other mut T,
    ) -> Writer<'other, T> {
        Writer {
            sink,
            spare: Vec::new(),
            generic_integers: self.generic_integers,
        }
    }

    /// An empty list for the field names of a struct of `length` fields.
    pub(super) fn names(&mut self, length: usize) -> Vec<&'static str> {
        self.spare
            .pop()
            .unwrap_or_else(|| Vec::with_capacity(length))
    }

    /// Writes bytes that are already in canonical form.
    pub(super) fn bytes(&mut self, bytes: &[u8]) {
        self.sink.accept(bytes);
    }

    /// Writes one value, serializing it again for the members of an object.
    pub(super) fn value<T: Serialize + ?Sized>(
        &mut self,
        value: &T,
        standing: Standing,
    ) -> Result<(), Refusal> {
        match value.serialize(ValueSerializer::new(self, standing, Pass::First))? {
            Shape::Written => Ok(()),
            Shape::Members => Err(RecordError::ChangedWhileWritten.into()),
            Shape::Struct { variant, mut names } => {
                self.struct_members(value, variant, &names)?;
                if self.spare.len() < SPARE_NAME_LISTS {
                    names.clear();
                    self.spare.push(names);
                }
                Ok(())
            }
            Shape::Map { names } => self.map_members(value, &names),
        }
    }

    /// Writes a JSON string, escaped as RFC 8785 requires.
    pub(super) fn text(&mut self, text: &str) {
        self.bytes(b"\"");
        self.characters(text);
        self.bytes(b"\"");
    }

    /// Writes the JSON string of what `value` displays, without a string of it.
    pub(super) fn displayed<T: Display + ?Sized>(&mut self, value: &T) -> Result<(), Refusal> {
        struct Body<'writer, 'sink, S>(&'writer mut Writer<'sink, S>);

        impl<S: CanonicalSink> fmt::Write for Body<'_, '_, S> {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                self.0.characters(text);
                Ok(())
            }
        }

        self.bytes(b"\"");
        fmt::write(&mut Body(self), format_args!("{value}")).map_err(|_| {
            <Refusal as serde::ser::Error>::custom("a value refused to be displayed")
        })?;
        self.bytes(b"\"");
        Ok(())
    }

    /// Writes the characters of a JSON string, between its quotes.
    fn characters(&mut self, text: &str) {
        let mut rest = text;
        // Runs of characters that stand as they are leave in one write each.
        // Every character to escape is one byte, so a position of bytes divides the text.
        while let Some(position) = rest.bytes().position(needs_escape) {
            let (plain, escaped) = rest.split_at(position);
            self.bytes(plain.as_bytes());
            let mut characters = escaped.chars();
            if let Some(character) = characters.next() {
                let Ok(()) = write_canonical_json_character(character, |bytes| {
                    self.bytes(bytes);
                    Ok::<_, std::convert::Infallible>(())
                });
            }
            rest = characters.as_str();
        }
        self.bytes(rest.as_bytes());
    }

    /// Writes the name of a member and the colon before its value.
    pub(super) fn name(&mut self, name: &str) {
        self.text(name);
        self.bytes(b":");
    }

    /// Writes the separator before every element but the first.
    pub(super) fn separate(&mut self, first: &mut bool) {
        if !std::mem::replace(first, false) {
            self.bytes(b",");
        }
    }
}

/// Whether a JSON string cannot hold the character of this byte as it is.
const fn needs_escape(byte: u8) -> bool {
    matches!(byte, b'"' | b'\\' | 0..=0x1f)
}
