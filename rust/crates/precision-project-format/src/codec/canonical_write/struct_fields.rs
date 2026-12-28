use serde::Serialize;
use serde::ser::{SerializeStruct, SerializeStructVariant};

use super::canonical_sink::CanonicalSink;
use super::error::Refusal;
use super::pass::Selection;
use super::shape::Shape;
use super::standing::Standing;
use super::writer::Writer;
use crate::codec::RecordError;

/// Struct name under which `serde_json` carries the text of a number of any precision.
pub(super) const SERDE_JSON_NUMBER: &str = "$serde_json::private::Number";
/// Struct name under which `serde_json` carries a fragment of JSON to be written as it is.
pub(super) const SERDE_JSON_RAW_VALUE: &str = "$serde_json::private::RawValue";

/// The fields of one serialization of a struct.
#[derive(Debug)]
pub(super) enum StructFields<'writer, 'sink, 'pass, S> {
    /// The first serialization, which takes the field names and writes nothing.
    Names {
        variant: Option<&'static str>,
        names: Vec<&'static str>,
    },
    /// A later serialization, which writes the selected fields.
    Members {
        writer: &'writer mut Writer<'sink, S>,
        names: &'pass [&'static str],
        selection: Selection,
        /// Position of the next field.
        position: usize,
        first: bool,
    },
    /// The text of a `serde_json` number, written when the struct ends.
    Number {
        writer: &'writer mut Writer<'sink, S>,
        text: Option<String>,
    },
}

impl<'writer, 'sink, 'pass, S: CanonicalSink> StructFields<'writer, 'sink, 'pass, S> {
    /// A JSON number is represented by one string field with the same name as its struct.
    pub(super) fn number(
        writer: &'writer mut Writer<'sink, S>,
        length: usize,
    ) -> Result<Self, Refusal> {
        if length != 1 {
            return Err(invalid_number());
        }
        Ok(Self::Number { writer, text: None })
    }

    pub(super) const fn members(
        writer: &'writer mut Writer<'sink, S>,
        names: &'pass [&'static str],
        selection: Selection,
    ) -> Self {
        Self::Members {
            writer,
            names,
            selection,
            position: 0,
            first: true,
        }
    }

    fn field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Refusal> {
        match self {
            Self::Names { names, .. } => names.push(key),
            Self::Members {
                writer,
                names,
                selection,
                position,
                first,
            } => {
                let current = *position;
                *position += 1;
                if names.get(current) != Some(&key) {
                    return Err(RecordError::ChangedWhileWritten.into());
                }
                let standing = match *selection {
                    Selection::Every => {
                        writer.separate(first);
                        Standing::Within
                    }
                    Selection::Only { position, standing } if position == current => standing,
                    Selection::Only { .. } => return Ok(()),
                };
                writer.name(key);
                writer.value(value, standing)?;
            }
            Self::Number { text, .. } => {
                if key != SERDE_JSON_NUMBER || text.is_some() {
                    return Err(invalid_number());
                }
                let captured = serde_content::Serializer::new()
                    .human_readable()
                    .serialize(value)
                    .map_err(RecordError::Capture)?;
                let serde_content::Value::String(number) = captured else {
                    return Err(invalid_number());
                };
                *text = Some(number.into_owned());
            }
        }
        Ok(())
    }

    fn close(self) -> Result<Shape, Refusal> {
        match self {
            Self::Names { variant, names, .. } => Ok(Shape::Struct { variant, names }),
            Self::Members {
                names, position, ..
            } => {
                if position == names.len() {
                    Ok(Shape::Members)
                } else {
                    Err(RecordError::ChangedWhileWritten.into())
                }
            }
            Self::Number { writer, text } => {
                writer.number_text(text.as_deref().ok_or_else(invalid_number)?)?;
                Ok(Shape::Written)
            }
        }
    }
}

fn invalid_number() -> Refusal {
    RecordError::Encode(serde_json::Error::io(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "a JSON number must carry exactly one named string",
    )))
    .into()
}

impl<S: CanonicalSink> SerializeStruct for StructFields<'_, '_, '_, S> {
    type Ok = Shape;
    type Error = Refusal;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Refusal> {
        self.field(key, value)
    }

    fn end(self) -> Result<Shape, Refusal> {
        self.close()
    }
}

impl<S: CanonicalSink> SerializeStructVariant for StructFields<'_, '_, '_, S> {
    type Ok = Shape;
    type Error = Refusal;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Refusal> {
        self.field(key, value)
    }

    fn end(self) -> Result<Shape, Refusal> {
        self.close()
    }
}
