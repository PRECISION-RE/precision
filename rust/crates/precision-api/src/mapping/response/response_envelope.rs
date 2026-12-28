use std::marker::PhantomData;

use serde::Serialize;
use serde::ser::{Error, Impossible, SerializeMap, SerializeStruct, Serializer};

/// Streams an envelope with measured repeated payloads represented by empty arrays.
pub(super) struct ResponseEnvelope<'a, R> {
    pub(super) envelope: &'a R,
    pub(super) arrays: &'a [(&'a str, usize, u64)],
}

impl<R: Serialize> Serialize for ResponseEnvelope<'_, R> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.envelope.serialize(EnvelopeSerializer {
            serializer,
            arrays: self.arrays,
        })
    }
}

struct EnvelopeSerializer<'a, S> {
    serializer: S,
    arrays: &'a [(&'a str, usize, u64)],
}

// Envelopes and their member keys have distinct accepted serialization shapes.
macro_rules! refuse_scalars {
    ($($method:ident($kind:ty)),* $(,)?) => {
        $(fn $method(self, _: $kind) -> Result<Self::Ok, Self::Error> {
            Err(Self::Error::custom("response envelope serialization shape is invalid"))
        })*
    };
}

macro_rules! refuse_compounds {
    () => {
        fn serialize_none(self) -> Result<Self::Ok, Self::Error> {
            Err(Self::Error::custom(
                "response envelope serialization shape is invalid",
            ))
        }
        fn serialize_some<T: Serialize + ?Sized>(self, _: &T) -> Result<Self::Ok, Self::Error> {
            Err(Self::Error::custom(
                "response envelope serialization shape is invalid",
            ))
        }
        fn serialize_unit(self) -> Result<Self::Ok, Self::Error> {
            Err(Self::Error::custom(
                "response envelope serialization shape is invalid",
            ))
        }
        fn serialize_unit_struct(self, _: &'static str) -> Result<Self::Ok, Self::Error> {
            Err(Self::Error::custom(
                "response envelope serialization shape is invalid",
            ))
        }
        fn serialize_unit_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
        ) -> Result<Self::Ok, Self::Error> {
            Err(Self::Error::custom(
                "response envelope serialization shape is invalid",
            ))
        }
        fn serialize_newtype_struct<T: Serialize + ?Sized>(
            self,
            _: &'static str,
            _: &T,
        ) -> Result<Self::Ok, Self::Error> {
            Err(Self::Error::custom(
                "response envelope serialization shape is invalid",
            ))
        }
        fn serialize_newtype_variant<T: Serialize + ?Sized>(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: &T,
        ) -> Result<Self::Ok, Self::Error> {
            Err(Self::Error::custom(
                "response envelope serialization shape is invalid",
            ))
        }
        fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
            Err(Self::Error::custom(
                "response envelope serialization shape is invalid",
            ))
        }
        fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, Self::Error> {
            Err(Self::Error::custom(
                "response envelope serialization shape is invalid",
            ))
        }
        fn serialize_tuple_struct(
            self,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeTupleStruct, Self::Error> {
            Err(Self::Error::custom(
                "response envelope serialization shape is invalid",
            ))
        }
        fn serialize_tuple_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeTupleVariant, Self::Error> {
            Err(Self::Error::custom(
                "response envelope serialization shape is invalid",
            ))
        }
        fn serialize_struct_variant(
            self,
            _: &'static str,
            _: u32,
            _: &'static str,
            _: usize,
        ) -> Result<Self::SerializeStructVariant, Self::Error> {
            Err(Self::Error::custom(
                "response envelope serialization shape is invalid",
            ))
        }
    };
}

impl<'a, S: Serializer> Serializer for EnvelopeSerializer<'a, S> {
    type Ok = S::Ok;
    type Error = S::Error;
    type SerializeSeq = Impossible<S::Ok, S::Error>;
    type SerializeTuple = Impossible<S::Ok, S::Error>;
    type SerializeTupleStruct = Impossible<S::Ok, S::Error>;
    type SerializeTupleVariant = Impossible<S::Ok, S::Error>;
    type SerializeMap = EnvelopeMap<'a, S::SerializeMap>;
    type SerializeStruct = EnvelopeStruct<'a, S::SerializeMap>;
    type SerializeStructVariant = Impossible<S::Ok, S::Error>;

    refuse_scalars! {
        serialize_bool(bool), serialize_i8(i8), serialize_i16(i16), serialize_i32(i32),
        serialize_i64(i64), serialize_u8(u8), serialize_u16(u16), serialize_u32(u32),
        serialize_u64(u64), serialize_f32(f32), serialize_f64(f64), serialize_char(char),
        serialize_str(&str), serialize_bytes(&[u8]),
    }
    refuse_compounds!();

    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Ok(EnvelopeMap {
            map: self.serializer.serialize_map(None)?,
            arrays: self.arrays,
            skip_value: false,
        })
    }

    fn serialize_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Ok(EnvelopeStruct {
            map: self.serialize_map(None)?,
        })
    }

    fn is_human_readable(&self) -> bool {
        self.serializer.is_human_readable()
    }
}

struct EnvelopeMap<'a, M> {
    map: M,
    arrays: &'a [(&'a str, usize, u64)],
    skip_value: bool,
}

impl<M: SerializeMap> SerializeMap for EnvelopeMap<'_, M> {
    type Ok = M::Ok;
    type Error = M::Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), M::Error> {
        self.skip_value = key.serialize(ArrayKey::<M::Error> {
            arrays: self.arrays,
            error: PhantomData,
        })?;
        if self.skip_value {
            Ok(())
        } else {
            self.map.serialize_key(key)
        }
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), M::Error> {
        if std::mem::take(&mut self.skip_value) {
            Ok(())
        } else {
            self.map.serialize_value(value)
        }
    }

    fn end(mut self) -> Result<M::Ok, M::Error> {
        for (field, count, _) in self.arrays {
            if *count != 0 {
                self.map.serialize_entry(field, &[] as &[()])?;
            }
        }
        self.map.end()
    }
}

struct EnvelopeStruct<'a, M> {
    map: EnvelopeMap<'a, M>,
}

impl<M: SerializeMap> SerializeStruct for EnvelopeStruct<'_, M> {
    type Ok = M::Ok;
    type Error = M::Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), M::Error> {
        self.map.serialize_entry(key, value)
    }

    fn end(self) -> Result<M::Ok, M::Error> {
        self.map.end()
    }
}

struct ArrayKey<'a, E> {
    arrays: &'a [(&'a str, usize, u64)],
    error: PhantomData<E>,
}

impl<E: Error> Serializer for ArrayKey<'_, E> {
    type Ok = bool;
    type Error = E;
    type SerializeSeq = Impossible<bool, E>;
    type SerializeTuple = Impossible<bool, E>;
    type SerializeTupleStruct = Impossible<bool, E>;
    type SerializeTupleVariant = Impossible<bool, E>;
    type SerializeMap = Impossible<bool, E>;
    type SerializeStruct = Impossible<bool, E>;
    type SerializeStructVariant = Impossible<bool, E>;

    refuse_scalars! {
        serialize_bool(bool), serialize_i8(i8), serialize_i16(i16), serialize_i32(i32),
        serialize_i64(i64), serialize_u8(u8), serialize_u16(u16), serialize_u32(u32),
        serialize_u64(u64), serialize_f32(f32), serialize_f64(f64), serialize_char(char),
        serialize_bytes(&[u8]),
    }
    refuse_compounds!();

    fn serialize_str(self, key: &str) -> Result<bool, E> {
        Ok(self
            .arrays
            .iter()
            .any(|(field, count, _)| *count != 0 && *field == key))
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, E> {
        Err(E::custom("response member key is not text"))
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self::SerializeStruct, E> {
        Err(E::custom("response member key is not text"))
    }
}

#[cfg(test)]
mod tests {
    use super::ResponseEnvelope;
    use crate::mapping::response::{ResponseEncoding, ResponseMeasure};
    use connectrpc::CodecFormat;
    use precision_contract::precision::analysis::v1 as wire;

    #[test]
    fn a_large_native_terminal_envelope_is_measured_without_heap_residency() {
        let response = wire::RecomputeSelectedAnalysisResponse {
            stop: wire::NativeOperationRefusal {
                code: "resource_exhausted".to_owned(),
                message: "escaped\"\\\nété".repeat(100_000),
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        let encoding = ResponseEncoding::new(CodecFormat::Json);
        let measure = ResponseMeasure::new(
            encoding,
            &wire::RecomputeSelectedAnalysisResponse::default(),
        )
        .unwrap();
        let expected = connectrpc::codec::encode_json(&response).unwrap().len() as u64;
        let mut length = 0;
        let allocations = allocation_counter::measure(|| {
            length = measure.length(&response, &[]).unwrap();
        });
        assert_eq!(length, expected);
        assert_eq!(allocations.bytes_max, 0, "{allocations:?}");
        assert_eq!(allocations.count_total, 0, "{allocations:?}");
    }

    #[test]
    fn struct_fields_stream_without_cloning_and_only_payload_arrays_are_replaced() {
        #[derive(serde::Serialize)]
        struct Envelope<'a> {
            #[serde(rename = "diagnostic\"\\é")]
            diagnostic: &'a str,
            results: &'a [u64],
        }
        let text = "quote\"\\\nété".repeat(100_000);
        let envelope = Envelope {
            diagnostic: &text,
            results: &[],
        };
        let arrays = [("results", 1, 0)];
        let expected = serde_json::to_vec(&envelope).unwrap().len() as u64;
        let mut length = 0;
        let allocations = allocation_counter::measure(|| {
            length = ResponseEncoding::json_length(&ResponseEnvelope {
                envelope: &envelope,
                arrays: &arrays,
            })
            .unwrap();
        });
        assert_eq!(length, expected);
        assert_eq!(allocations.bytes_max, 0, "{allocations:?}");
        assert_eq!(allocations.count_total, 0, "{allocations:?}");
    }
}
