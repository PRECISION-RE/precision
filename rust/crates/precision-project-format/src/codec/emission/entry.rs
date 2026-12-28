use std::ops::ControlFlow;

use precision_wire_model::{
    Projection, SourceContext, WireCharacters, WireNode, WireText, WireValue, try_project,
    try_project_character_text_in, try_project_utf8_text_in,
};

use super::emitter::Emitter;
use super::{ByteSink, EmissionMode, EmissionSink};
use crate::codec::EmissionError;

/// Writes the canonical form of `value` to `sink`, refusing the first fault of the projection or the sink.
///
/// # Errors
///
/// The first protocol fault, numeric refusal or sink refusal of the emission.
pub fn emit_scoped<V: WireValue + ?Sized>(
    value: &V,
    mode: EmissionMode,
    sink: &mut dyn EmissionSink,
) -> Result<(), EmissionError> {
    emit_scoped_until(value, mode, sink, &mut || ControlFlow::Continue(()))
}

/// Writes the canonical form of `value` to `sink`, ending as [`EmissionError::Stopped`] once `cancellation` breaks.
///
/// `cancellation` is polled before every node and during text emission. A break is the
/// caller's global stop and is distinct from the local search stops of member and character lookups,
/// which never reach the caller.
///
/// # Errors
///
/// [`EmissionError::Stopped`] on the caller's break, otherwise the first protocol fault, numeric
/// refusal or sink refusal of the emission.
pub fn emit_scoped_until<V: WireValue + ?Sized>(
    value: &V,
    mode: EmissionMode,
    sink: &mut dyn EmissionSink,
    cancellation: &mut dyn FnMut() -> ControlFlow<()>,
) -> Result<(), EmissionError> {
    emit_scoped_until_with_context(value, mode, sink, cancellation, None)
}

pub(super) fn emit_scoped_until_with_context<V: WireValue + ?Sized>(
    value: &V,
    _mode: EmissionMode,
    sink: &mut dyn EmissionSink,
    cancellation: &mut dyn FnMut() -> ControlFlow<()>,
    context: Option<precision_wire_model::SourceContext<'_>>,
) -> Result<(), EmissionError> {
    let projected = {
        let context = context.as_ref();
        let mut emitter = Emitter::new(sink, cancellation, context);
        let mut consume = |node: WireNode<'_>| {
            emitter.node(node)?;
            Ok::<_, EmissionError>(ControlFlow::Continue(()))
        };
        match context {
            Some(context) => precision_wire_model::try_project_in(context, value, &mut consume),
            None => try_project(value, &mut consume),
        }
    };
    projection_result(projected?)
}

pub(in crate::codec) fn emit_character_text_with_context(
    characters: &dyn WireCharacters,
    sink: &mut dyn EmissionSink,
    cancellation: &mut dyn FnMut() -> ControlFlow<()>,
    context: SourceContext<'_>,
) -> Result<(), EmissionError> {
    let projected = {
        let mut emitter = Emitter::new(sink, cancellation, Some(&context));
        try_project_character_text_in(&context, characters, &mut |characters| {
            emitter.checkpoint()?;
            emitter.quoted(|emitter| emitter.characters(characters))?;
            Ok::<_, EmissionError>(ControlFlow::Continue(()))
        })
    };
    projection_result(projected?)
}

pub(in crate::codec) fn emit_utf8_text_with_context(
    text: &str,
    sink: &mut dyn EmissionSink,
    cancellation: &mut dyn FnMut() -> ControlFlow<()>,
    context: SourceContext<'_>,
) -> Result<(), EmissionError> {
    let mut emitter = Emitter::new(sink, cancellation, Some(&context));
    let projected = try_project_utf8_text_in(&context, text, &mut |text| {
        emitter.node(WireNode::Text(WireText::Utf8(text)))?;
        Ok::<_, EmissionError>(ControlFlow::Continue(()))
    })?;
    projection_result(projected)
}

fn projection_result(projected: Projection) -> Result<(), EmissionError> {
    match projected {
        Projection::Completed => Ok(()),
        Projection::Stopped => Err(EmissionError::Stopped),
    }
}

pub(in crate::codec) fn emit_declared_member_name(
    name: &str,
    mode: EmissionMode,
    first: bool,
    sink: &mut dyn EmissionSink,
) -> Result<(), EmissionError> {
    if !first {
        sink.accept(b",")?;
    }
    emit_scoped(&name, mode, sink)?;
    sink.accept(b":")
}

pub(in crate::codec) fn declared_member_workspace_bytes()
-> Result<u64, precision_wire_model::ProjectionError> {
    precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<Emitter<'_, '_>>(),
            size_of::<(&str, &dyn WireValue, bool, &mut dyn EmissionSink)>(),
            size_of::<(
                &mut Emitter<'_, '_>,
                precision_wire_model::WireText<'_>,
                &mut bool,
            )>(),
            size_of::<WireNode<'_>>(),
            size_of::<Result<Projection, precision_wire_model::ProjectionVisitError<EmissionError>>>(
            ),
        ],
    )
}

/// Canonical bytes of `value` in `mode`.
///
/// # Errors
///
/// The first refusal of [`emit_scoped`].
pub fn encode_scoped<V: WireValue + ?Sized>(
    value: &V,
    mode: EmissionMode,
) -> Result<Vec<u8>, EmissionError> {
    let mut sink = ByteSink::default();
    emit_scoped(value, mode, &mut sink)?;
    Ok(sink.into_bytes())
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
    use precision_binary_model::StageAddress;
    use precision_binary_model::{InputIdentity, VirtualAddress};
    use precision_claims::{
        AnalysisRequest, Claim, ClaimContent, Element, EvidenceClass, FactValue, NameRole,
        NamespaceEvidence, NamespaceId, NativeQualification, NativeQualificationRefusal, Producer,
        ProducerName, ProducerVersion, ReadCertificate, ReadObservation, ReadSelector,
        SelectedAnalysis, SelectedAnalysisSet, SourceClass, SymbolName,
    };
    use precision_resource_bounds::{
        BoundDeclarations, BoundRole, ResourceAdmission, ResourceBound, ResourceBounds,
        ResourceRunOwner,
    };
    use precision_types::IntegerValue;
    use precision_wire_model::{
        MemberVisitor, WireCharacters, WireNode, WireObject, WireText, WireValue,
    };
    use serde::Serialize;

    use super::super::{ByteSink, CompareSink, CountSink, HashSink};
    use super::{EmissionMode, emit_scoped, emit_scoped_until, encode_scoped};
    use crate::codec::{EmissionError, encode_identity, encode_record};

    #[test]
    fn selected_member_requires_a_root_before_its_name_is_written() {
        #[derive(Debug)]
        struct MissingRoot;
        impl WireValue for MissingRoot {
            fn visit_root(&self, _: &mut precision_wire_model::NodeVisitor<'_>) -> ControlFlow<()> {
                ControlFlow::Continue(())
            }
        }
        #[derive(Debug)]
        struct Object(MissingRoot);
        impl WireValue for Object {
            fn visit_root(
                &self,
                visitor: &mut precision_wire_model::NodeVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireNode::Object(self))
            }
        }
        impl WireObject for Object {
            fn visit_members(&self, _: &mut MemberVisitor<'_>) -> ControlFlow<()> {
                panic!("eager traversal entered")
            }
            fn visit_represented_members(
                &self,
                visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireText::Utf8("name"), &self.0)
            }
        }
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            let mut sink = ByteSink::default();
            let result = emit_scoped(&Object(MissingRoot), mode, &mut sink);
            assert!(matches!(
                result,
                Err(EmissionError::Projection(
                    precision_wire_model::ProjectionError::ZeroRoot
                ))
            ));
            assert_eq!(sink.into_bytes(), b"{");
        }
    }

    #[test]
    fn canonical_member_replay_projects_only_each_selected_value() {
        #[derive(Debug)]
        struct Value<'a> {
            count: &'a std::cell::Cell<usize>,
            value: u64,
        }
        impl WireValue for Value<'_> {
            fn visit_root(
                &self,
                visitor: &mut precision_wire_model::NodeVisitor<'_>,
            ) -> ControlFlow<()> {
                self.count.set(self.count.get() + 1);
                visitor(WireNode::Unsigned(self.value))
            }
        }
        #[derive(Debug)]
        struct Object<'a> {
            first: Value<'a>,
            second: Value<'a>,
        }
        impl WireValue for Object<'_> {
            fn visit_root(
                &self,
                visitor: &mut precision_wire_model::NodeVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireNode::Object(self))
            }
        }
        impl WireObject for Object<'_> {
            fn visit_members(&self, _: &mut MemberVisitor<'_>) -> ControlFlow<()> {
                panic!("eager traversal entered")
            }
            fn visit_represented_members(
                &self,
                visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireText::Utf8("z"), &self.first)?;
                visitor(WireText::Utf8("a"), &self.second)
            }
        }
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            let count = std::cell::Cell::new(0);
            let object = Object {
                first: Value {
                    count: &count,
                    value: 2,
                },
                second: Value {
                    count: &count,
                    value: 1,
                },
            };
            assert_eq!(encode_scoped(&object, mode).unwrap(), br#"{"a":1,"z":2}"#);
            assert_eq!(count.get(), 2);
        }
    }

    #[test]
    fn selected_provider_completion_fault_prevents_later_members() {
        #[derive(Debug)]
        struct Faulty;
        impl WireValue for Faulty {
            fn visit_root(
                &self,
                visitor: &mut precision_wire_model::NodeVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireNode::Unsigned(1))?;
                ControlFlow::Break(())
            }
        }
        #[derive(Debug)]
        struct Object(Faulty);
        impl WireValue for Object {
            fn visit_root(
                &self,
                visitor: &mut precision_wire_model::NodeVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireNode::Object(self))
            }
        }
        impl WireObject for Object {
            fn visit_members(&self, _: &mut MemberVisitor<'_>) -> ControlFlow<()> {
                panic!("eager traversal entered")
            }
            fn visit_represented_members(
                &self,
                visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
            ) -> ControlFlow<()> {
                visitor(WireText::Utf8("a"), &self.0)?;
                visitor(WireText::Utf8("z"), &true)
            }
        }
        let mut sink = ByteSink::default();
        let result = emit_scoped(&Object(Faulty), EmissionMode::Record, &mut sink);
        assert!(matches!(
            result,
            Err(EmissionError::Projection(
                precision_wire_model::ProjectionError::ProducerStopped
            ))
        ));
        assert_eq!(sink.into_bytes(), br#"{"a":1"#);
    }

    #[derive(Debug, Serialize)]
    struct Scalars {
        text: String,
        control: String,
        single: f32,
        double: f64,
        big: i128,
        unsigned: u64,
        negative: i64,
        flag: bool,
        nothing: Option<bool>,
    }

    impl WireValue for Scalars {
        fn visit_root(
            &self,
            visitor: &mut precision_wire_model::NodeVisitor<'_>,
        ) -> ControlFlow<()> {
            visitor(WireNode::Object(self))
        }
    }

    impl WireObject for Scalars {
        fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
            visitor(
                WireText::Utf8("text"),
                WireNode::Text(WireText::Utf8(&self.text)),
            )?;
            visitor(
                WireText::Utf8("control"),
                WireNode::Text(WireText::Utf8(&self.control)),
            )?;
            visitor(WireText::Utf8("single"), WireNode::Float32(self.single))?;
            visitor(WireText::Utf8("double"), WireNode::Float64(self.double))?;
            visitor(WireText::Utf8("big"), WireNode::Signed128(self.big))?;
            visitor(
                WireText::Utf8("unsigned"),
                WireNode::Unsigned(self.unsigned),
            )?;
            visitor(WireText::Utf8("negative"), WireNode::Signed(self.negative))?;
            visitor(WireText::Utf8("flag"), WireNode::Boolean(self.flag))?;
            visitor(WireText::Utf8("nothing"), WireNode::Null)
        }
    }

    fn scalars() -> Scalars {
        Scalars {
            text: String::from("quote \" slash \\ tab \t 𐐀"),
            control: String::from("\u{1}\u{8}\u{c}\n\r\u{1f}"),
            single: 0.1,
            double: -2.5e-7,
            big: i128::MIN,
            unsigned: 9_007_199_254_740_991,
            negative: -9_007_199_254_740_991,
            flag: true,
            nothing: None,
        }
    }

    #[test]
    fn the_record_form_matches_the_record_codec_for_every_scalar_kind() {
        let value = scalars();
        assert_eq!(
            encode_scoped(&value, EmissionMode::Record).unwrap(),
            encode_record(&value).unwrap()
        );
    }

    #[test]
    fn the_identity_form_matches_the_identity_codec_for_every_scalar_kind() {
        let value = scalars();
        assert_eq!(
            encode_scoped(&value, EmissionMode::Identity).unwrap(),
            encode_identity(&value).unwrap()
        );
    }

    #[test]
    fn heterogeneous_tuples_match_owned_identity_and_record_encoding() {
        let triple = (1_u8, Some("source"), None::<u64>);
        let quadruple = (1_u8, "source", Some(3_u64), false);
        assert_eq!(
            encode_scoped(&triple, EmissionMode::Identity).unwrap(),
            encode_identity(&triple).unwrap()
        );
        assert_eq!(
            encode_scoped(&triple, EmissionMode::Record).unwrap(),
            encode_record(&triple).unwrap()
        );
        assert_eq!(
            encode_scoped(&quadruple, EmissionMode::Identity).unwrap(),
            encode_identity(&quadruple).unwrap()
        );
        assert_eq!(
            encode_scoped(&quadruple, EmissionMode::Record).unwrap(),
            encode_record(&quadruple).unwrap()
        );
    }

    #[derive(Debug)]
    struct Members(Vec<(&'static str, u8)>);

    impl WireValue for Members {
        fn visit_root(
            &self,
            visitor: &mut precision_wire_model::NodeVisitor<'_>,
        ) -> ControlFlow<()> {
            visitor(WireNode::Object(self))
        }
    }

    impl WireObject for Members {
        fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
            for (name, value) in &self.0 {
                visitor(WireText::Utf8(name), WireNode::Unsigned(u64::from(*value)))?;
            }
            ControlFlow::Continue(())
        }
    }

    #[test]
    fn members_follow_the_utf16_order_of_their_names_in_both_forms() {
        let members = Members(vec![("b", 0), ("\u{10000}", 1), ("a", 2), ("\u{ffff}", 3)]);
        assert_eq!(
            encode_scoped(&members, EmissionMode::Record).unwrap(),
            "{\"a\":2,\"b\":0,\"\u{10000}\":1,\"\u{ffff}\":3}".as_bytes()
        );
        assert_eq!(
            encode_scoped(&members, EmissionMode::Identity).unwrap(),
            "{\"a\":2,\"b\":0,\"\u{10000}\":1,\"\u{ffff}\":3}".as_bytes()
        );
    }

    #[test]
    fn a_repeated_member_name_keeps_its_first_occurrence() {
        let members = Members(vec![("a", 1), ("b", 2), ("a", 3)]);
        assert_eq!(
            encode_scoped(&members, EmissionMode::Record).unwrap(),
            "{\"a\":1,\"b\":2}".as_bytes()
        );
    }

    /// Breaks the caller's cancellation on the poll after `stop_after` polls.
    fn cancel_after(stop_after: usize) -> impl FnMut() -> ControlFlow<()> {
        let mut polls = 0_usize;
        move || {
            polls += 1;
            if polls > stop_after {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        }
    }

    #[test]
    fn caller_cancellation_ends_the_emission_as_stopped_at_every_node() {
        let members = Members(vec![("a", 1), ("b", 2), ("c", 3)]);
        let mut polls = 0_usize;
        let mut full = ByteSink::default();
        emit_scoped_until(&members, EmissionMode::Record, &mut full, &mut || {
            polls += 1;
            ControlFlow::Continue(())
        })
        .unwrap();
        let full = full.into_bytes();
        assert_eq!(full, encode_scoped(&members, EmissionMode::Record).unwrap());
        assert!(polls > 1, "the root and every member are polled");
        for stop_after in 0..polls {
            let mut sink = ByteSink::default();
            let result = emit_scoped_until(
                &members,
                EmissionMode::Record,
                &mut sink,
                &mut cancel_after(stop_after),
            );
            assert!(
                matches!(result, Err(EmissionError::Stopped)),
                "a caller break after {stop_after} polls ends the emission as stopped, got {result:?}"
            );
            assert!(full.starts_with(&sink.into_bytes()));
        }
    }

    #[test]
    fn local_search_stops_inside_an_object_never_surface_as_caller_cancellation() {
        let members = Members(vec![("a", 1), ("b", 2), ("a", 3)]);
        let mut sink = ByteSink::default();
        emit_scoped_until(&members, EmissionMode::Record, &mut sink, &mut || {
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(sink.into_bytes(), "{\"a\":1,\"b\":2}".as_bytes());
    }

    #[test]
    fn each_emission_polls_only_its_own_cancellation() {
        let members = Members(vec![("a", 1), ("b", 2)]);
        let mut first_polls = 0_usize;
        emit_scoped_until(
            &members,
            EmissionMode::Record,
            &mut ByteSink::default(),
            &mut || {
                first_polls += 1;
                ControlFlow::Continue(())
            },
        )
        .unwrap();
        let polls_after_first = first_polls;
        let mut second_polls = 0_usize;
        emit_scoped_until(
            &members,
            EmissionMode::Record,
            &mut ByteSink::default(),
            &mut || {
                second_polls += 1;
                ControlFlow::Continue(())
            },
        )
        .unwrap();
        assert!(polls_after_first > 0);
        assert_eq!(first_polls, polls_after_first);
        assert_eq!(second_polls, polls_after_first);
    }

    #[test]
    fn a_cancelled_emission_leaves_no_state_for_the_next_one() {
        let members = Members(vec![("a", 1), ("b", 2)]);
        let mut cancelled = ByteSink::default();
        let stopped = emit_scoped_until(
            &members,
            EmissionMode::Identity,
            &mut cancelled,
            &mut cancel_after(1),
        );
        assert!(matches!(stopped, Err(EmissionError::Stopped)));
        assert_eq!(
            encode_scoped(&members, EmissionMode::Identity).unwrap(),
            "{\"a\":1,\"b\":2}".as_bytes()
        );
    }

    /// A member name streamed character by character, as a dynamic decimal or hexadecimal name is.
    #[derive(Debug)]
    struct StreamedName(String);

    impl WireCharacters for StreamedName {
        fn utf8_len(&self) -> usize {
            self.0.len()
        }

        fn visit_characters(
            &self,
            visitor: &mut precision_wire_model::CharacterVisitor<'_>,
        ) -> ControlFlow<()> {
            for character in self.0.chars() {
                visitor(character)?;
            }
            ControlFlow::Continue(())
        }
    }

    #[derive(Debug)]
    struct StreamedMembers(Vec<(StreamedName, u8)>);

    impl WireValue for StreamedMembers {
        fn visit_root(
            &self,
            visitor: &mut precision_wire_model::NodeVisitor<'_>,
        ) -> ControlFlow<()> {
            visitor(WireNode::Object(self))
        }
    }

    impl WireObject for StreamedMembers {
        fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
            for (name, value) in &self.0 {
                visitor(
                    WireText::Characters(name),
                    WireNode::Unsigned(u64::from(*value)),
                )?;
            }
            ControlFlow::Continue(())
        }
    }

    fn streamed(names: impl IntoIterator<Item = (String, u8)>) -> StreamedMembers {
        StreamedMembers(
            names
                .into_iter()
                .map(|(name, value)| (StreamedName(name), value))
                .collect(),
        )
    }

    #[test]
    fn decimal_member_names_follow_utf16_order_and_keep_the_first_occurrence() {
        let members = streamed(
            [(10_u32, 1), (9, 2), (100, 3), (10, 4)]
                .into_iter()
                .map(|(name, value)| (name.to_string(), value)),
        );
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert_eq!(
                encode_scoped(&members, mode).unwrap(),
                "{\"10\":1,\"100\":3,\"9\":2}".as_bytes()
            );
        }
    }

    #[test]
    fn hexadecimal_member_names_follow_utf16_order_and_keep_the_first_occurrence() {
        let members = streamed(
            [(0xff_u32, 1), (0xa, 2), (0x1f, 3), (0x100, 4), (0xa, 5)]
                .into_iter()
                .map(|(name, value)| (format!("{name:x}"), value)),
        );
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert_eq!(
                encode_scoped(&members, mode).unwrap(),
                "{\"100\":4,\"1f\":3,\"a\":2,\"ff\":1}".as_bytes()
            );
        }
    }

    #[test]
    fn streamed_names_compare_surrogate_pairs_by_utf16_code_units() {
        let members = streamed(
            ["\u{ffff}", "\u{10001}", "a", "\u{10000}"]
                .into_iter()
                .zip(1..)
                .map(|(name, value)| (name.to_owned(), value)),
        );
        assert_eq!(
            encode_scoped(&members, EmissionMode::Record).unwrap(),
            "{\"a\":3,\"\u{10000}\":4,\"\u{10001}\":2,\"\u{ffff}\":1}".as_bytes()
        );
    }

    #[test]
    fn namespace_evidence_matches_the_record_and_identity_codecs() {
        let input = InputIdentity::of_content(b"input");
        let evidence = NamespaceEvidence {
            namespace: NamespaceId::new(input),
            reads: ReadCertificate::new(vec![
                ReadObservation::builder()
                    .selector(ReadSelector::Policy)
                    .witness(input)
                    .build(),
            ]),
            qualification: NativeQualification {
                references: Vec::new(),
                return_reads: vec![VirtualAddress::new(1), VirtualAddress::new(u64::MAX)],
                return_queries: Vec::new(),
                mapping: input,
                refusals: vec![NativeQualificationRefusal::UnprovenRoot {
                    address: VirtualAddress::new(2),
                }],
            },
        };
        assert_eq!(
            encode_scoped(&evidence, EmissionMode::Record).unwrap(),
            encode_record(&evidence).unwrap()
        );
        assert_eq!(
            encode_scoped(&evidence, EmissionMode::Identity).unwrap(),
            encode_identity(&evidence).unwrap()
        );
    }

    #[test]
    fn the_count_hash_and_compare_passes_agree_with_the_written_bytes() {
        let value = scalars();
        let written = encode_scoped(&value, EmissionMode::Identity).unwrap();
        let mut counted = CountSink::default();
        emit_scoped(&value, EmissionMode::Identity, &mut counted).unwrap();
        assert_eq!(counted.count(), u64::try_from(written.len()).unwrap());
        let mut hashed = HashSink::new();
        emit_scoped(&value, EmissionMode::Identity, &mut hashed).unwrap();
        assert_eq!(hashed.finish(), InputIdentity::of_content(&written));
        let mut compared = CompareSink::new(&written);
        emit_scoped(&value, EmissionMode::Identity, &mut compared).unwrap();
        compared.finish().unwrap();
    }

    #[test]
    fn integer_values_match_the_record_and_identity_codecs() {
        let values = [
            IntegerValue::from_signed_bytes_be(&[0x00]),
            IntegerValue::from_signed_bytes_be(&[0x7f]),
            IntegerValue::from_signed_bytes_be(&[0x80]),
            IntegerValue::from_signed_bytes_be(&[0xff, 0x01]),
            IntegerValue::from_signed_bytes_be(&[
                0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            ]),
        ];
        for value in &values {
            assert_eq!(
                encode_scoped(value, EmissionMode::Record).unwrap(),
                encode_record(value).unwrap()
            );
            assert_eq!(
                encode_scoped(value, EmissionMode::Identity).unwrap(),
                encode_identity(value).unwrap()
            );
        }
    }

    fn selection(namespace: u8, level: TrackingLevel) -> SelectedAnalysis {
        let attribution = AttributionRecord::builder()
            .client(ClientName::new("cli").unwrap())
            .author(AuthorName::new("auteur").unwrap())
            .build();
        SelectedAnalysis::builder()
            .namespace(NamespaceId::new(InputIdentity::from_digest(
                [namespace; 32],
            )))
            .request(
                AnalysisRequest::builder()
                    .input(InputIdentity::of_content(b"actual input"))
                    .producer(
                        Producer::builder()
                            .name(ProducerName::new("native").unwrap())
                            .version(ProducerVersion::new("fixture").unwrap())
                            .build(),
                    )
                    .additional_entries(vec![VirtualAddress::new(0), VirtualAddress::new(u64::MAX)])
                    .minimum_string_characters(u32::MAX)
                    .build(),
            )
            .selected_by(level.project(&attribution))
            .build()
    }

    #[test]
    fn selected_analysis_sets_match_the_record_and_identity_codecs() {
        let set = SelectedAnalysisSet::new(vec![
            selection(2, TrackingLevel::Minimal),
            selection(1, TrackingLevel::Complete),
        ])
        .unwrap();
        assert_eq!(
            encode_scoped(&set, EmissionMode::Record).unwrap(),
            encode_record(&set).unwrap()
        );
        assert_eq!(
            encode_scoped(&set, EmissionMode::Identity).unwrap(),
            encode_identity(&set).unwrap()
        );
    }

    #[test]
    fn run_attestations_match_the_record_and_identity_codecs() {
        let mut declarations = BoundDeclarations::default();
        declarations.declare(ResourceBound::ProjectRecordSize, BoundRole::Attestation);
        let owner = ResourceRunOwner::builder()
            .bounds(&ResourceBounds::default())
            .declarations(&declarations)
            .build();
        ResourceAdmission::checked_total(
            &owner.resources(),
            ResourceBound::ProjectRecordSize,
            0,
            1,
        )
        .unwrap();
        let attestation = owner.attestation().unwrap();
        assert!(
            attestation.iter().next().is_some(),
            "the consumed attested resource is an entry of the attestation"
        );
        assert_eq!(
            encode_scoped(&attestation, EmissionMode::Record).unwrap(),
            encode_record(&attestation).unwrap()
        );
        assert_eq!(
            encode_scoped(&attestation, EmissionMode::Identity).unwrap(),
            encode_identity(&attestation).unwrap()
        );
    }

    fn golden_content() -> ClaimContent {
        let record = AttributionRecord::builder()
            .client(ClientName::new("cli").unwrap())
            .author(AuthorName::new("someone").unwrap())
            .build();
        ClaimContent::builder()
            .bounds(&ResourceBounds::default())
            .element(Element::new(
                InputIdentity::of_content(b"the analysed image"),
                StageAddress::RuntimeImage(VirtualAddress::new(0x1000)),
            ))
            .value(FactValue::Name {
                name: SymbolName::new("WinMain").unwrap(),
                role: NameRole::Primary,
            })
            .source(SourceClass::DebugInformation)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("pdb-import").unwrap())
                    .version(ProducerVersion::new("1.0.0").unwrap())
                    .build(),
            )
            .attribution(TrackingLevel::Minimal.project(&record))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap()
    }

    #[test]
    fn claim_content_and_stored_claims_match_the_record_and_identity_codecs() {
        let content = golden_content();
        let claim = Claim::new(content.clone());
        assert_eq!(
            encode_scoped(&content, EmissionMode::Identity).unwrap(),
            encode_identity(&content).unwrap()
        );
        assert_eq!(
            encode_scoped(&claim, EmissionMode::Record).unwrap(),
            encode_record(&claim).unwrap()
        );
        assert_eq!(
            encode_scoped(&claim, EmissionMode::Identity).unwrap(),
            encode_identity(&claim).unwrap()
        );
    }

    fn decision_with_analysis() -> precision_claims::ClaimDecision {
        let revision = precision_journal_model::AnalysisRevision::builder()
            .canonical(precision_journal_model::Sequence::NONE)
            .incarnation(InputIdentity::of_content(b"examined-store"))
            .derived(precision_journal_model::Sequence::NONE)
            .view(InputIdentity::of_content(b"examined-view"))
            .build();
        let namespace = precision_claims::ExaminedNamespace::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(b"examined")))
            .read_revision(revision)
            .reads(ReadCertificate::new(Vec::new()))
            .references(Vec::new())
            .build();
        let analysis = precision_claims::ExaminedAnalysis::builder()
            .revision(revision)
            .namespaces(vec![precision_claims::ExaminedNamespaceEntry::Inline(
                namespace,
            )])
            .build();
        precision_claims::ClaimDecision::builder()
            .conflict("11".repeat(32).parse().unwrap())
            .predecessors(vec!["22".repeat(32).parse().unwrap()])
            .maybe_analysis(Some(analysis))
            .build()
            .unwrap()
    }

    #[test]
    fn a_decision_examined_analysis_matches_the_record_and_identity_codecs() {
        let decision = decision_with_analysis();
        assert_eq!(
            encode_scoped(&decision, EmissionMode::Record).unwrap(),
            encode_record(&decision).unwrap()
        );
        assert_eq!(
            encode_scoped(&decision, EmissionMode::Identity).unwrap(),
            encode_identity(&decision).unwrap()
        );
    }

    #[test]
    fn a_stored_record_longer_than_the_canonical_form_is_refused_by_the_compare_pass() {
        let value = scalars();
        let mut longer = encode_scoped(&value, EmissionMode::Record).unwrap();
        longer.push(b' ');
        let mut compared = CompareSink::new(&longer);
        emit_scoped(&value, EmissionMode::Record, &mut compared).unwrap();
        assert!(matches!(compared.finish(), Err(EmissionError::Mismatch)));
    }

    #[test]
    fn a_changed_byte_is_refused_by_the_compare_pass() {
        let value = scalars();
        let mut written = encode_scoped(&value, EmissionMode::Record).unwrap();
        written[0] = b'[';
        let mut compared = CompareSink::new(&written);
        assert!(matches!(
            emit_scoped(&value, EmissionMode::Record, &mut compared),
            Err(EmissionError::Mismatch)
        ));
    }

    #[test]
    fn an_unsafe_integer_is_refused_as_the_record_codec_refuses_it() {
        let value = Scalars {
            unsigned: 9_007_199_254_740_992,
            ..scalars()
        };
        assert!(matches!(
            encode_scoped(&value, EmissionMode::Record),
            Err(EmissionError::UnsafeInteger {
                negative: false,
                ..
            })
        ));
        assert!(encode_record(&value).is_err());
    }
}
