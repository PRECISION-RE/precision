use serde::{Serialize, Serializer, ser::Error, ser::Impossible};

use super::sequence_probe::SequenceProbe;

pub(super) struct SequenceLengthSerializer;

type CapturedLength = (Option<usize>, usize);
type ProbeError = serde::de::value::Error;

fn unexpected<T>() -> Result<T, ProbeError> {
    Err(ProbeError::custom(
        "the integer must serialize as a sequence",
    ))
}

macro_rules! reject_scalar {
    ($($method:ident($argument:ty)),* $(,)?) => {
        $(fn $method(self, _value: $argument) -> Result<Self::Ok, Self::Error> { unexpected() })*
    };
}

impl Serializer for SequenceLengthSerializer {
    type Ok = CapturedLength;
    type Error = ProbeError;
    type SerializeSeq = SequenceProbe;
    type SerializeTuple = Impossible<CapturedLength, ProbeError>;
    type SerializeTupleStruct = Impossible<CapturedLength, ProbeError>;
    type SerializeTupleVariant = Impossible<CapturedLength, ProbeError>;
    type SerializeMap = Impossible<CapturedLength, ProbeError>;
    type SerializeStruct = Impossible<CapturedLength, ProbeError>;
    type SerializeStructVariant = Impossible<CapturedLength, ProbeError>;

    reject_scalar!(
        serialize_bool(bool),
        serialize_i8(i8),
        serialize_i16(i16),
        serialize_i32(i32),
        serialize_i64(i64),
        serialize_i128(i128),
        serialize_u8(u8),
        serialize_u16(u16),
        serialize_u32(u32),
        serialize_u64(u64),
        serialize_u128(u128),
        serialize_f32(f32),
        serialize_f64(f64),
        serialize_char(char),
        serialize_str(&str),
        serialize_bytes(&[u8])
    );

    fn serialize_seq(self, length: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Ok(SequenceProbe {
            announced: length,
            observed: 0,
        })
    }
    fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
        unexpected()
    }
    fn serialize_some<T: Serialize + ?Sized>(self, _value: &T) -> Result<Self::Ok, Self::Error> {
        unexpected()
    }
    fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
        unexpected()
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<Self::Ok, Self::Error> {
        unexpected()
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
    ) -> Result<Self::Ok, Self::Error> {
        unexpected()
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        unexpected()
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<Self::Ok, Self::Error> {
        unexpected()
    }
    fn serialize_tuple(self, _length: usize) -> Result<Self::SerializeTuple, Self::Error> {
        unexpected()
    }
    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _length: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        unexpected()
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _length: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        unexpected()
    }
    fn serialize_map(self, _length: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        unexpected()
    }
    fn serialize_struct(
        self,
        _name: &'static str,
        _length: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        unexpected()
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        _variant: &'static str,
        _length: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        unexpected()
    }
}
