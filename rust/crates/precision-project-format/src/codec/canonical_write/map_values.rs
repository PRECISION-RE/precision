use serde::Serialize;
use serde::ser::SerializeMap;

use super::canonical_sink::CanonicalSink;
use super::discard::Discard;
use super::error::Refusal;
use super::pass::MapOrder;
use super::shape::Shape;
use super::standing::Standing;
use super::writer::Writer;
use crate::codec::RecordError;
use crate::codec::first_members::member_name;
use crate::codec::safe_integer::refuse_unsafe_integers;

/// The entries of one serialization of a map.
#[derive(Debug)]
pub(super) enum MapValues<'writer, 'sink, 'pass, S> {
    /// The first serialization, which takes the member names and writes nothing.
    Names { names: Vec<String> },
    /// The second serialization, which writes the values.
    Members {
        writer: &'writer mut Writer<'sink, S>,
        names: &'pass [String],
        order: MapOrder<'pass>,
        /// Position of the next value.
        position: usize,
        /// Whether a key has no value yet.
        pending: bool,
        first: bool,
    },
}

impl<'writer, 'sink, 'pass, S: CanonicalSink> MapValues<'writer, 'sink, 'pass, S> {
    pub(super) const fn members(
        writer: &'writer mut Writer<'sink, S>,
        names: &'pass [String],
        order: MapOrder<'pass>,
    ) -> Self {
        Self::Members {
            writer,
            names,
            order,
            position: 0,
            pending: false,
            first: true,
        }
    }

    /// Writes the value of the pending key.
    fn value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Refusal> {
        let Self::Members {
            writer,
            names,
            order,
            position,
            pending,
            first,
        } = self
        else {
            return Ok(());
        };
        if !std::mem::replace(pending, false) {
            return Ok(());
        }
        let current = *position;
        *position += 1;
        let Some(name) = names.get(current) else {
            return Err(RecordError::ChangedWhileWritten.into());
        };
        match order {
            MapOrder::AsSerialized => {
                writer.separate(first);
                writer.name(name);
                writer.value(value, Standing::Within)
            }
            MapOrder::Apart { dropped, values } => {
                if dropped.get(current) == Some(&true) {
                    return writer.nested(&mut Discard).value(value, Standing::Alone);
                }
                let Some(written) = values.get_mut(current) else {
                    return Err(RecordError::ChangedWhileWritten.into());
                };
                writer.nested(written).value(value, Standing::Within)
            }
        }
    }

    /// Gives a key that had no value the value of nothing.
    fn settle(&mut self) -> Result<(), Refusal> {
        if matches!(self, Self::Members { pending: true, .. }) {
            self.value(&())?;
        }
        Ok(())
    }
}

impl<S: CanonicalSink> SerializeMap for MapValues<'_, '_, '_, S> {
    type Ok = Shape;
    type Error = Refusal;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Refusal> {
        self.settle()?;
        let mut captured = serde_content::Serializer::new()
            .human_readable()
            .serialize(key)
            .map_err(RecordError::Capture)?;
        refuse_unsafe_integers(&mut captured)?;
        let name = member_name(&captured)?;
        match self {
            Self::Names { names } => names.push(name),
            Self::Members {
                names,
                position,
                pending,
                ..
            } => {
                if names.get(*position) != Some(&name) {
                    return Err(RecordError::ChangedWhileWritten.into());
                }
                *pending = true;
            }
        }
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Refusal> {
        self.value(value)
    }

    fn end(mut self) -> Result<Shape, Refusal> {
        self.settle()?;
        match self {
            Self::Names { names } => Ok(Shape::Map { names }),
            Self::Members {
                names, position, ..
            } => {
                if position == names.len() {
                    Ok(Shape::Members)
                } else {
                    Err(RecordError::ChangedWhileWritten.into())
                }
            }
        }
    }
}
