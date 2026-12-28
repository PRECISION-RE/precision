use std::fmt::Display;

use serde::Serialize;
use serde::ser::Serializer;

use super::canonical_sink::CanonicalSink;
use super::error::Refusal;
use super::map_values::MapValues;
use super::pass::Pass;
use super::sequence::Sequence;
use super::shape::Shape;
use super::standing::Standing;
use super::struct_fields::{SERDE_JSON_NUMBER, SERDE_JSON_RAW_VALUE, StructFields};
use super::writer::Writer;
use crate::codec::RecordError;

/// The serializer of one value, which writes what it can and reports the members left to write.
#[derive(Debug)]
pub(super) struct ValueSerializer<'writer, 'sink, 'pass, S> {
    writer: &'writer mut Writer<'sink, S>,
    standing: Standing,
    pass: Pass<'pass>,
}

impl<'writer, 'sink, 'pass, S: CanonicalSink> ValueSerializer<'writer, 'sink, 'pass, S> {
    pub(super) const fn new(
        writer: &'writer mut Writer<'sink, S>,
        standing: Standing,
        pass: Pass<'pass>,
    ) -> Self {
        Self {
            writer,
            standing,
            pass,
        }
    }

    /// The fields of a struct or of a struct variant.
    fn fields(
        self,
        variant: Option<&'static str>,
        length: usize,
    ) -> StructFields<'writer, 'sink, 'pass, S> {
        match self.pass {
            Pass::Struct {
                variant: expected,
                names,
                selection,
            } if expected == variant => StructFields::members(self.writer, names, selection),
            Pass::First | Pass::Map { .. } | Pass::Struct { .. } => StructFields::Names {
                variant,
                names: self.writer.names(length),
            },
        }
    }
}

impl<'writer, 'sink, 'pass, S: CanonicalSink> Serializer
    for ValueSerializer<'writer, 'sink, 'pass, S>
{
    type Ok = Shape;
    type Error = Refusal;

    type SerializeSeq = Sequence<'writer, 'sink, S>;
    type SerializeTuple = Sequence<'writer, 'sink, S>;
    type SerializeTupleStruct = Sequence<'writer, 'sink, S>;
    type SerializeTupleVariant = Sequence<'writer, 'sink, S>;
    type SerializeMap = MapValues<'writer, 'sink, 'pass, S>;
    type SerializeStruct = StructFields<'writer, 'sink, 'pass, S>;
    type SerializeStructVariant = StructFields<'writer, 'sink, 'pass, S>;

    fn serialize_bool(self, value: bool) -> Result<Shape, Refusal> {
        self.writer.bytes(if value { b"true" } else { b"false" });
        Ok(Shape::Written)
    }

    fn serialize_i8(self, value: i8) -> Result<Shape, Refusal> {
        self.serialize_i64(value.into())
    }

    fn serialize_i16(self, value: i16) -> Result<Shape, Refusal> {
        self.serialize_i64(value.into())
    }

    fn serialize_i32(self, value: i32) -> Result<Shape, Refusal> {
        self.serialize_i64(value.into())
    }

    fn serialize_i64(self, value: i64) -> Result<Shape, Refusal> {
        self.writer.integer(value < 0, value.unsigned_abs())?;
        Ok(Shape::Written)
    }

    fn serialize_i128(self, value: i128) -> Result<Shape, Refusal> {
        self.writer.decimal_string(value);
        Ok(Shape::Written)
    }

    fn serialize_u8(self, value: u8) -> Result<Shape, Refusal> {
        self.serialize_u64(value.into())
    }

    fn serialize_u16(self, value: u16) -> Result<Shape, Refusal> {
        self.serialize_u64(value.into())
    }

    fn serialize_u32(self, value: u32) -> Result<Shape, Refusal> {
        self.serialize_u64(value.into())
    }

    fn serialize_u64(self, value: u64) -> Result<Shape, Refusal> {
        self.writer.integer(false, value)?;
        Ok(Shape::Written)
    }

    fn serialize_u128(self, value: u128) -> Result<Shape, Refusal> {
        self.writer.decimal_string(value);
        Ok(Shape::Written)
    }

    fn serialize_f32(self, value: f32) -> Result<Shape, Refusal> {
        self.serialize_f64(value.into())
    }

    fn serialize_f64(self, value: f64) -> Result<Shape, Refusal> {
        self.writer.float(value, self.standing)?;
        Ok(Shape::Written)
    }

    fn serialize_char(self, value: char) -> Result<Shape, Refusal> {
        self.serialize_str(value.encode_utf8(&mut [0; char::MAX_LEN_UTF8]))
    }

    fn serialize_str(self, value: &str) -> Result<Shape, Refusal> {
        self.writer.text(value);
        Ok(Shape::Written)
    }

    fn collect_str<T: Display + ?Sized>(self, value: &T) -> Result<Shape, Refusal> {
        self.writer.displayed(value)?;
        Ok(Shape::Written)
    }

    fn serialize_bytes(self, value: &[u8]) -> Result<Shape, Refusal> {
        self.writer.bytes(b"[");
        let mut first = true;
        for byte in value {
            self.writer.separate(&mut first);
            self.writer.integer(false, u64::from(*byte))?;
        }
        self.writer.bytes(b"]");
        Ok(Shape::Written)
    }

    fn serialize_none(self) -> Result<Shape, Refusal> {
        self.serialize_unit()
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Shape, Refusal> {
        self.writer.value(value, Standing::Within)?;
        Ok(Shape::Written)
    }

    fn serialize_unit(self) -> Result<Shape, Refusal> {
        self.writer.bytes(b"null");
        Ok(Shape::Written)
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<Shape, Refusal> {
        self.serialize_unit()
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
    ) -> Result<Shape, Refusal> {
        self.serialize_str(variant)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<Shape, Refusal> {
        self.serialize_some(value)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Shape, Refusal> {
        self.writer.bytes(b"{");
        self.writer.name(variant);
        self.writer.value(value, Standing::Within)?;
        self.writer.bytes(b"}");
        Ok(Shape::Written)
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, Refusal> {
        Ok(Sequence::open(self.writer, b"]"))
    }

    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, Refusal> {
        Ok(Sequence::open(self.writer, b"]"))
    }

    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleStruct, Refusal> {
        Ok(Sequence::open(self.writer, b"]"))
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, Refusal> {
        self.writer.bytes(b"{");
        self.writer.name(variant);
        Ok(Sequence::open(self.writer, b"]}"))
    }

    fn serialize_map(self, length: Option<usize>) -> Result<Self::SerializeMap, Refusal> {
        Ok(match self.pass {
            Pass::Map { names, order } => MapValues::members(self.writer, names, order),
            Pass::First | Pass::Struct { .. } => MapValues::Names {
                names: Vec::with_capacity(length.unwrap_or_default()),
            },
        })
    }

    fn serialize_struct(
        self,
        name: &'static str,
        length: usize,
    ) -> Result<Self::SerializeStruct, Refusal> {
        match name {
            SERDE_JSON_NUMBER => StructFields::number(self.writer, length),
            SERDE_JSON_RAW_VALUE => Err(Refusal::from(RecordError::Encode(serde_json::Error::io(
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "a raw value cannot be proven canonical",
                ),
            )))),
            _ => Ok(self.fields(None, length)),
        }
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        length: usize,
    ) -> Result<Self::SerializeStructVariant, Refusal> {
        Ok(self.fields(Some(variant), length))
    }
}
