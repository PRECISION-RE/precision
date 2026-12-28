use serde::Serialize;
use serde::ser::{SerializeSeq, SerializeTuple, SerializeTupleStruct, SerializeTupleVariant};

use super::canonical_sink::CanonicalSink;
use super::error::Refusal;
use super::shape::Shape;
use super::standing::Standing;
use super::writer::Writer;

/// An array being written, element by element.
#[derive(Debug)]
pub(super) struct Sequence<'writer, 'sink, S> {
    writer: &'writer mut Writer<'sink, S>,
    first: bool,
    /// What ends the array, and the object of a variant around it.
    end: &'static [u8],
}

impl<'writer, 'sink, S: CanonicalSink> Sequence<'writer, 'sink, S> {
    pub(super) fn open(writer: &'writer mut Writer<'sink, S>, end: &'static [u8]) -> Self {
        writer.bytes(b"[");
        Self {
            writer,
            first: true,
            end,
        }
    }

    fn element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Refusal> {
        self.writer.separate(&mut self.first);
        self.writer.value(value, Standing::Within)
    }

    fn close(self) -> Shape {
        self.writer.bytes(self.end);
        Shape::Written
    }
}

impl<S: CanonicalSink> SerializeSeq for Sequence<'_, '_, S> {
    type Ok = Shape;
    type Error = Refusal;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Refusal> {
        self.element(value)
    }

    fn end(self) -> Result<Shape, Refusal> {
        Ok(self.close())
    }
}

impl<S: CanonicalSink> SerializeTuple for Sequence<'_, '_, S> {
    type Ok = Shape;
    type Error = Refusal;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Refusal> {
        self.element(value)
    }

    fn end(self) -> Result<Shape, Refusal> {
        Ok(self.close())
    }
}

impl<S: CanonicalSink> SerializeTupleStruct for Sequence<'_, '_, S> {
    type Ok = Shape;
    type Error = Refusal;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Refusal> {
        self.element(value)
    }

    fn end(self) -> Result<Shape, Refusal> {
        Ok(self.close())
    }
}

impl<S: CanonicalSink> SerializeTupleVariant for Sequence<'_, '_, S> {
    type Ok = Shape;
    type Error = Refusal;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Refusal> {
        self.element(value)
    }

    fn end(self) -> Result<Shape, Refusal> {
        Ok(self.close())
    }
}
