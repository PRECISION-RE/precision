//! The `ProtoJSON` buffa writes validates against the JSON Schema the projection publishes, for every message of the
//! contract, and the generated wire types write the same JSON as the descriptors do.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use buffa::Message;
use buffa_descriptor::reflect::DynamicMessage;
use precision_contract::precision::analysis::v1::{
    Disagreement, ImportedSymbol, LoadInputResponse, Section,
};
use precision_contract::precision::annotation::v1::{
    ConflictOutcome, GetAnnotationsResponse, UndoRequest,
};
use precision_contract_projection::SchemaProjector;
use proptest::prelude::*;
use serde::Serialize;
use serde_json::Value;

use crate::arbitrary_message::arbitrary_message;
use crate::support::contract_model;

/// Prefix of the full names of the messages of the contract.
const CONTRACT_PREFIX: &str = "precision.";

/// Prefix of the full names of the messages of the registry options, which no operation carries.
const REGISTRY_PREFIX: &str = "precision.registry.";

#[test]
fn arbitrary_native_values_respect_declared_choice_sets_and_byte_length_ceilings() {
    use precision_contract::precision::analysis::v1::{NativeInvalidLength, NativeResourceLimit};
    let expected_units = std::collections::BTreeSet::from(
        ["bytes", "entries", "milliseconds", "depth", "steps"].map(str::to_owned),
    );
    let model = contract_model();
    let mut units = std::collections::BTreeSet::new();
    let mut lengths = std::collections::BTreeSet::new();
    for seed in 0..64 {
        let limit = arbitrary_message(&model, "precision.analysis.v1.NativeResourceLimit", seed);
        let limit = NativeResourceLimit::decode_from_slice(&limit.encode_to_vec()).unwrap();
        assert!(expected_units.contains(&limit.unit));
        units.insert(limit.unit);
        let length = arbitrary_message(&model, "precision.analysis.v1.NativeInvalidLength", seed);
        let length = NativeInvalidLength::decode_from_slice(&length.encode_to_vec())
            .unwrap()
            .length;
        assert!(u8::try_from(length).is_ok());
        lengths.insert(length);
    }
    assert_eq!(units, expected_units);
    assert!(lengths.contains(&u32::from(u8::MAX)));
    assert!(lengths.len() > 1);
}

/// The names of the messages of the contract with the validator of the schema of each, built once.
fn validators() -> &'static BTreeMap<String, jsonschema::Validator> {
    static VALIDATORS: OnceLock<BTreeMap<String, jsonschema::Validator>> = OnceLock::new();
    VALIDATORS.get_or_init(|| {
        let model = contract_model();
        let projector = SchemaProjector::new(&model);
        message_names()
            .into_iter()
            .map(|name| {
                let schema = projector.message_schema(&name).unwrap();
                let validator = jsonschema::draft202012::new(&schema)
                    .unwrap_or_else(|error| panic!("the schema of {name} is invalid: {error}"));
                (name, validator)
            })
            .collect()
    })
}

/// The full names of the messages that requests and responses are made of, the registry options left out.
fn message_names() -> Vec<String> {
    let model = contract_model();
    model
        .pool()
        .messages()
        .iter()
        .map(buffa_descriptor::MessageDescriptor::full_name)
        .filter(|name| name.starts_with(CONTRACT_PREFIX) && !name.starts_with(REGISTRY_PREFIX))
        .filter(|name| {
            !model
                .message(name)
                .and_then(|message| message.options())
                .and_then(|options| options.map_entry)
                .unwrap_or(false)
        })
        .map(str::to_owned)
        .collect()
}

fn json_of(message: &DynamicMessage) -> Value {
    serde_json::from_str(&message.to_json().unwrap()).unwrap()
}

proptest! {
    #[test]
    fn the_protojson_of_arbitrary_instances_of_every_message_validates_against_its_schema(seed in any::<u64>()) {
        let model = contract_model();
        for (name, validator) in validators() {
            let instance = json_of(&arbitrary_message(&model, name, seed));

            let errors: Vec<String> = validator
                .iter_errors(&instance)
                .map(|error| error.to_string())
                .collect();

            prop_assert!(errors.is_empty(), "{name}: {instance}\n{errors:?}");
        }
    }
}

#[test]
fn every_message_of_the_contract_is_checked_and_the_instances_are_not_all_empty() {
    let names = message_names();
    let model = contract_model();

    assert!(names.len() > 50, "only {} messages", names.len());
    let non_empty = names
        .iter()
        .filter(|name| json_of(&arbitrary_message(&model, name, 7)) != serde_json::json!({}))
        .count();
    assert!(
        non_empty * 2 > names.len(),
        "{non_empty} of {} are not empty",
        names.len()
    );
}

#[test]
fn the_schema_refuses_what_it_should_so_the_conformance_check_can_fail() {
    let validator = &validators()["precision.analysis.v1.Section"];

    assert!(!validator.is_valid(&serde_json::json!({ "startAddress": 5 })));
    assert!(!validator.is_valid(&serde_json::json!({ "unknown": true })));
    assert!(validator.is_valid(&serde_json::json!({ "startAddress": "5" })));
}

/// The JSON of the generated type built from the binary form of `instance`.
fn generated_json<M: Message + Serialize>(instance: &DynamicMessage) -> Value {
    let generated = M::decode_from_slice(&instance.encode_to_vec()).unwrap();
    serde_json::to_value(&generated).unwrap()
}

/// Checks that the generated type `M` writes the JSON the descriptors write, for several instances.
fn same_json<M: Message + Serialize>(name: &str) {
    let model = contract_model();
    for seed in 0..64 {
        let instance = arbitrary_message(&model, name, seed);

        assert_eq!(
            generated_json::<M>(&instance),
            json_of(&instance),
            "{name} seed {seed}"
        );
    }
}

#[test]
fn the_generated_types_write_the_json_the_descriptors_write() {
    same_json::<LoadInputResponse>("precision.analysis.v1.LoadInputResponse");
    same_json::<Section>("precision.analysis.v1.Section");
    same_json::<ImportedSymbol>("precision.analysis.v1.ImportedSymbol");
    same_json::<Disagreement>("precision.analysis.v1.Disagreement");
    same_json::<UndoRequest>("precision.annotation.v1.UndoRequest");
    same_json::<ConflictOutcome>("precision.annotation.v1.ConflictOutcome");
    same_json::<GetAnnotationsResponse>("precision.annotation.v1.GetAnnotationsResponse");
}

#[test]
fn a_sixty_four_bit_value_is_a_decimal_string_in_the_json_of_the_generated_type() {
    let section = Section {
        start_address: u64::MAX,
        runtime_length: 1 << 63,
        ..Default::default()
    };

    let json = serde_json::to_value(&section).unwrap();

    assert_eq!(json["startAddress"], "18446744073709551615");
    assert_eq!(json["runtimeLength"], "9223372036854775808");
}
