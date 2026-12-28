use super::StoredMemberLiteral;
use super::fieldwise::stored_members;
use precision_binary_model::VirtualAddress;
use precision_claims::{
    AnalysisRequest, AnalysisRequestSourceError, Producer, ProducerNameKind, ProducerSourceError,
    ProducerVersionKind,
};

stored_members! {
    Producer, ProducerSourceError, 2;
    literals &[
        StoredMemberLiteral::bounded_text::<ProducerNameKind>(),
        StoredMemberLiteral::bounded_text::<ProducerVersionKind>(),
    ];
    0: "name" => project_bounded_text::<ProducerNameKind> => Field0,
    1: "version" => project_bounded_text::<ProducerVersionKind> => Field1,
}

stored_members! {
    AnalysisRequest, AnalysisRequestSourceError, 4;
    prefix br#"{"additional_entries":[],"#;
    literals &[
        StoredMemberLiteral::EMPTY_ARRAY,
        StoredMemberLiteral::SHA256,
        StoredMemberLiteral::U32,
        StoredMemberLiteral::object::<Producer, 2>(),
    ];
    0: "additional_entries" => project_sequence::<VirtualAddress> => Field2,
    1: "input" => project_input_identity => Field0,
    2: "minimum_string_characters" => project_u32_number => Field3,
    3: "producer" => project_object::<Producer, 2> => Field1,
}
