use super::counting_writer::CountingWriter;
use buffa::Message;
use connectrpc::{CodecFormat, ConnectError, ErrorCode, RequestContext};
use serde::Serialize;

/// Authoritative response codec carried by the dispatcher.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ResponseEncoding {
    format: CodecFormat,
}

impl ResponseEncoding {
    /// Exact UTF-8 bytes of a diagnostic through the shared checked counting sink.
    ///
    /// # Errors
    /// Original formatting or checked byte-counter failure.
    pub(crate) fn display_length(message: impl std::fmt::Display) -> std::io::Result<u64> {
        use std::io::Write;
        let mut counter = CountingWriter::default();
        counter.write_fmt(format_args!("{message}"))?;
        Ok(counter.bytes())
    }

    /// Fixed counting writer, formatting arguments and result slots.
    pub(crate) const fn display_state_bytes() -> usize {
        size_of::<CountingWriter>()
            + size_of::<std::fmt::Arguments<'static>>()
            + size_of::<std::io::Result<()>>()
            + size_of::<std::io::Result<u64>>()
    }

    /// Resolves the authoritative codec of this dispatched response.
    ///
    /// # Errors
    /// Missing dispatcher codec metadata.
    pub(crate) fn of(context: &RequestContext) -> Result<Self, ConnectError> {
        context
            .extensions()
            .get::<CodecFormat>()
            .copied()
            .map(|format| Self { format })
            .ok_or_else(|| ConnectError::new(ErrorCode::Internal, "response codec is missing"))
    }

    /// Whether the response uses `ProtoJSON` encoding.
    pub(crate) const fn is_json(self) -> bool {
        matches!(self.format, CodecFormat::Json)
    }

    pub(crate) const fn json() -> Self {
        Self {
            format: CodecFormat::Json,
        }
    }

    /// Fixed codec state and result slots used by one length traversal.
    pub(crate) const fn state_bytes(self) -> usize {
        let result = size_of::<Result<u64, ConnectError>>();
        match self.format {
            CodecFormat::Json => Self::json_state_bytes(),
            CodecFormat::Proto => result + size_of::<Result<u32, buffa::EncodeError>>(),
            _ => result,
        }
    }

    /// Fixed serializer, counting writer and result slots of one JSON traversal.
    pub(crate) const fn json_state_bytes() -> usize {
        size_of::<Result<u64, ConnectError>>()
            + size_of::<CountingWriter>()
            + size_of::<serde_json::Serializer<&mut CountingWriter>>()
            + size_of::<Result<(), serde_json::Error>>()
    }

    /// Exact encoded bytes without retaining the wire response.
    ///
    /// # Errors
    /// Unsupported codec, serialization failure or codec length overflow.
    pub(crate) fn length<M: Message + Serialize>(self, message: &M) -> Result<u64, ConnectError> {
        self.length_with(message, || message.try_encoded_len())
    }

    /// Exact owned-message bytes using the caller's admitted cache storage.
    ///
    /// # Errors
    /// Unsupported codec, serialization failure or codec length overflow.
    pub(crate) fn length_with_cache<M: Message + Serialize>(
        self,
        message: &M,
        cache: &mut buffa::SizeCache,
    ) -> Result<u64, ConnectError> {
        cache.clear();
        self.length_with(message, || {
            buffa::checked_encode_size(message.compute_size(cache))
        })
    }

    /// Exact borrowed-message bytes through its generated protobuf and JSON encoders.
    ///
    /// # Errors
    /// Unsupported codec, serialization failure or codec length overflow.
    pub(crate) fn view_length<'view, V: buffa::ViewEncode<'view> + Serialize>(
        self,
        message: &V,
        cache: &mut buffa::SizeCache,
    ) -> Result<u64, ConnectError> {
        cache.clear();
        self.length_with(message, || {
            buffa::checked_encode_size(message.compute_size(cache))
        })
    }

    fn length_with<M: Serialize>(
        self,
        message: &M,
        protobuf_length: impl FnOnce() -> Result<u32, buffa::EncodeError>,
    ) -> Result<u64, ConnectError> {
        match self.format {
            CodecFormat::Proto => Self::protobuf_length(protobuf_length()),
            CodecFormat::Json => Self::json_length(message),
            _ => Err(ConnectError::new(
                ErrorCode::Unimplemented,
                "response codec is unsupported",
            )),
        }
    }

    /// Emits the complete authoritative message into caller-admitted fixed storage.
    ///
    /// # Errors
    /// Unsupported codec, original serialization failure or encoded-size refusal.
    pub(crate) fn encode_into<M: Message + Serialize>(
        self,
        message: &M,
        cache: &mut buffa::SizeCache,
        output: &mut [u8],
    ) -> Result<u64, ConnectError> {
        let capacity = output.len();
        let mut remaining = output;
        match self.format {
            CodecFormat::Proto => {
                let maximum = u32::try_from(capacity).unwrap_or(u32::MAX);
                match message.try_encode_bounded_with_cache(maximum, cache, &mut remaining) {
                    Err(source @ buffa::EncodeError::ExceedsBudget { .. }) => {
                        return Err(ConnectError::new(
                            ErrorCode::Internal,
                            "protobuf response exceeds its prepaid output storage",
                        )
                        .with_source(source));
                    }
                    result => {
                        Self::protobuf_length(result)?;
                    }
                }
            }
            CodecFormat::Json => {
                serde_json::to_writer(&mut remaining, message).map_err(|source| {
                    ConnectError::new(ErrorCode::Internal, "JSON response cannot be encoded")
                        .with_source(source)
                })?;
            }
            _ => {
                return Err(ConnectError::new(
                    ErrorCode::Unimplemented,
                    "response codec is unsupported",
                ));
            }
        }
        Ok((capacity - remaining.len()) as u64)
    }

    /// Fixed serializer, output slice and result slots of one final emission.
    #[expect(
        clippy::mut_mut,
        reason = "the type serde_json builds to write into a slice"
    )]
    pub(crate) const fn emission_state_bytes(self) -> usize {
        let common =
            size_of::<&mut [u8]>() + size_of::<usize>() + size_of::<Result<u64, ConnectError>>();
        match self.format {
            CodecFormat::Json => {
                common
                    + size_of::<serde_json::Serializer<&mut &mut [u8]>>()
                    + size_of::<Result<(), serde_json::Error>>()
            }
            CodecFormat::Proto => common + size_of::<Result<u32, buffa::EncodeError>>(),
            _ => common,
        }
    }

    /// Checks a composed protobuf size through the authoritative codec limit.
    ///
    /// # Errors
    /// The original typed protobuf encoding-size refusal.
    pub(crate) fn checked_protobuf_length(bytes: u64) -> Result<u64, ConnectError> {
        Self::protobuf_length(
            u32::try_from(bytes)
                .map_err(|_| buffa::EncodeError::MessageTooLarge)
                .and_then(buffa::checked_encode_size),
        )
    }

    fn protobuf_length(length: Result<u32, buffa::EncodeError>) -> Result<u64, ConnectError> {
        length.map(u64::from).map_err(|source| {
            ConnectError::new(
                ErrorCode::ResourceExhausted,
                "protobuf response exceeds the codec's message limit",
            )
            .with_source(source)
        })
    }

    /// Exact JSON bytes through the checked counting sink.
    ///
    /// # Errors
    /// Serialization or checked byte-counter failure, preserving its source.
    pub(crate) fn json_length<M: Serialize>(message: &M) -> Result<u64, ConnectError> {
        Self::measure_json(message).map_err(|source| {
            ConnectError::new(ErrorCode::Internal, "JSON response cannot be measured")
                .with_source(source)
        })
    }

    pub(crate) fn measure_json<M: Serialize>(message: &M) -> Result<u64, serde_json::Error> {
        let mut counter = CountingWriter::default();
        serde_json::to_writer(&mut counter, message)?;
        Ok(counter.bytes())
    }

    #[cfg(test)]
    pub(crate) const fn new(format: CodecFormat) -> Self {
        Self { format }
    }
}

#[cfg(test)]
mod tests {
    use super::ResponseEncoding;
    use connectrpc::CodecFormat;
    use precision_contract::precision::analysis::v1 as wire;

    fn assert_view_bytes<'view, V, M>(view: &V, owned: &M, json_scalar_count: u64)
    where
        V: buffa::ViewEncode<'view> + serde::Serialize,
        M: buffa::Message + serde::Serialize,
    {
        for codec in [CodecFormat::Proto, CodecFormat::Json] {
            let expected = match codec {
                CodecFormat::Proto => connectrpc::codec::encode_proto(owned).unwrap().len(),
                CodecFormat::Json => connectrpc::codec::encode_json(owned).unwrap().len(),
                _ => panic!("a case this test does not drive"),
            };
            let allocation = allocation_counter::measure(|| {
                assert_eq!(
                    ResponseEncoding::new(codec)
                        .view_length(view, &mut buffa::SizeCache::new())
                        .unwrap(),
                    expected as u64
                );
            });
            let scalar_count = if matches!(codec, CodecFormat::Json) {
                json_scalar_count
            } else {
                0
            };
            let scalar_bytes = u64::MAX.to_string().len() as u64;
            eprintln!(
                "view codec={codec:?} encoded={expected} allocations={} total={} peak={}",
                allocation.count_total, allocation.bytes_total, allocation.bytes_max
            );
            assert_eq!(allocation.count_total, scalar_count, "codec {codec:?}");
            assert_eq!(allocation.bytes_total, scalar_count * scalar_bytes);
            assert_eq!(
                allocation.bytes_max,
                if scalar_count == 0 { 0 } else { scalar_bytes }
            );
        }
    }

    #[test]
    fn borrowed_refusal_measurement_matches_both_codecs_without_owned_text() {
        for length in [0, 1, 127, 128, 16_383, 16_384] {
            let ascii = "x".repeat(length);
            assert_eq!(ascii.len(), length);
            for message in [ascii, "é\"\\\n".repeat(length)] {
                let view = wire::NativeOperationRefusalView {
                    code: "resource_exhausted",
                    message: &message,
                    ..Default::default()
                };
                let owned = wire::NativeOperationRefusal {
                    code: view.code.to_owned(),
                    message: message.clone(),
                    ..Default::default()
                };
                assert_view_bytes(&view, &owned, 0);
            }
        }
    }

    #[test]
    fn nested_borrowed_refusals_keep_generated_presence_and_length_framing() {
        use buffa::MessageView;
        for (length, refusal_bytes) in [(104, 127), (105, 128), (16_359, 16_383), (16_360, 16_384)]
        {
            let refusal = wire::NativeOperationRefusal {
                code: "failed_precondition".to_owned(),
                message: "x".repeat(length),
                ..Default::default()
            };
            assert_eq!(
                buffa::Message::try_encoded_len(&refusal).unwrap(),
                refusal_bytes
            );
            let owned = wire::NativeRecomputeResult {
                namespace_id: "a".repeat(64),
                observed_revision:
                    precision_contract::precision::annotation::v1::AnalysisRevision {
                        canonical: u64::MAX,
                        derived: u64::MAX,
                        incarnation: "b".repeat(64),
                        view: "c".repeat(64),
                        ..Default::default()
                    }
                    .into(),
                outcome: Some(wire::native_recompute_result::Outcome::Refused(Box::new(
                    refusal,
                ))),
                ..Default::default()
            };
            let source = connectrpc::codec::encode_proto(&owned).unwrap();
            let view = wire::NativeRecomputeResultView::decode_view(&source).unwrap();
            assert_view_bytes(&view, &owned, 2);
        }
    }

    #[test]
    fn borrowed_measurement_reuses_the_supplied_spill_buffer() {
        use buffa::MessageView;
        let item = wire::NativeRecomputeResult {
            observed_revision: precision_contract::precision::annotation::v1::AnalysisRevision {
                canonical: u64::MAX,
                ..Default::default()
            }
            .into(),
            outcome: Some(wire::native_recompute_result::Outcome::Refused(Box::new(
                wire::NativeOperationRefusal {
                    code: "not_found".to_owned(),
                    message: "missing input".to_owned(),
                    ..Default::default()
                },
            ))),
            ..Default::default()
        };
        let owned = wire::RecomputeSelectedAnalysisResponse {
            results: vec![item; 100],
            ..Default::default()
        };
        let original = connectrpc::codec::encode_proto(&owned).unwrap();
        let view = wire::RecomputeSelectedAnalysisResponseView::decode_view(&original).unwrap();
        let spill = Vec::<u32>::with_capacity(300);
        let pointer = spill.as_ptr();
        let capacity = spill.capacity();
        let mut cache = buffa::SizeCache::with_spill_buffer(spill);
        for _ in 0..2 {
            let allocation = allocation_counter::measure(|| {
                assert_eq!(
                    ResponseEncoding::new(CodecFormat::Proto)
                        .view_length(&view, &mut cache)
                        .unwrap(),
                    original.len() as u64,
                );
            });
            assert_eq!(allocation.count_total, 0);
            assert_eq!(allocation.bytes_max, 0);
            assert_eq!(cache.reserve(), 300);
        }
        let spill = cache.into_spill_buffer();
        assert_eq!(spill.as_ptr(), pointer);
        assert_eq!(spill.capacity(), capacity);
    }

    #[test]
    fn checked_protobuf_length_preserves_its_typed_original_cause() {
        use std::error::Error;
        let refused = ResponseEncoding::new(CodecFormat::Proto)
            .length_with(&(), || Err(buffa::EncodeError::MessageTooLarge))
            .unwrap_err();
        assert_eq!(refused.code, connectrpc::ErrorCode::ResourceExhausted);
        assert!(matches!(
            refused
                .source()
                .unwrap()
                .downcast_ref::<buffa::EncodeError>(),
            Some(buffa::EncodeError::MessageTooLarge)
        ));
    }

    #[test]
    fn unary_nested_diagnostics_match_both_actual_encoders_at_length_boundaries() {
        for length in [0, 1, 127, 128, 16_383, 16_384] {
            let response = wire::RecomputeSelectedAnalysisResponse {
                stop: wire::NativeOperationRefusal {
                    code: "resource_exhausted".to_owned(),
                    message: "é\"\\\n".repeat(length),
                    ..Default::default()
                }
                .into(),
                ..Default::default()
            };
            for codec in [CodecFormat::Proto, CodecFormat::Json] {
                let actual = match codec {
                    CodecFormat::Proto => connectrpc::codec::encode_proto(&response).unwrap(),
                    CodecFormat::Json => connectrpc::codec::encode_json(&response).unwrap(),
                    _ => panic!("a case this test does not drive"),
                };
                assert_eq!(
                    ResponseEncoding::new(codec).length(&response).unwrap(),
                    u64::try_from(actual.len()).unwrap(),
                    "codec {codec:?}, diagnostic repetitions {length}",
                );
            }
        }
    }
}
