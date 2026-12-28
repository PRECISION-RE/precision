//! Every unsigned 64-bit request or answer field has an address or quantity classification.
//! Addresses render in hexadecimal; counts, widths and bit positions remain decimal.

use std::collections::BTreeSet;

use precision_command_line::constants::{ADDRESS_FIELDS, COUNT_FIELDS};
use serde_json::Value;

use crate::support::tree;

/// Pattern the schema gives an unsigned 64-bit value written in decimal.
const UNSIGNED_DECIMAL_PATTERN: &str = "^[0-9]+$";

/// The names of the properties whose schema is an unsigned 64-bit decimal, or an array of them.
fn unsigned_64_fields(schema: &Value, found: &mut BTreeSet<String>) {
    match schema {
        Value::Object(object) => {
            if let Some(Value::Object(properties)) = object.get("properties") {
                for (name, property) in properties {
                    if is_unsigned_64(property) {
                        found.insert(name.clone());
                    }
                }
            }
            for value in object.values() {
                unsigned_64_fields(value, found);
            }
        }
        Value::Array(items) => {
            for item in items {
                unsigned_64_fields(item, found);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn is_unsigned_64(schema: &Value) -> bool {
    let own = schema.get("pattern").and_then(Value::as_str) == Some(UNSIGNED_DECIMAL_PATTERN);
    let items = schema
        .get("items")
        .and_then(|items| items.get("pattern"))
        .and_then(Value::as_str)
        == Some(UNSIGNED_DECIMAL_PATTERN);
    own || items
}

#[test]
fn every_unsigned_64_bit_request_and_answer_field_is_an_address_or_a_count() {
    let tree = tree();
    let mut found = BTreeSet::new();
    for command in tree.model().commands() {
        unsigned_64_fields(command.input_schema(), &mut found);
        unsigned_64_fields(command.output_schema(), &mut found);
    }

    let unlisted: Vec<&String> = found
        .iter()
        .filter(|name| {
            !ADDRESS_FIELDS.contains(&name.as_str()) && !COUNT_FIELDS.contains(&name.as_str())
        })
        .collect();

    assert_eq!(unlisted, Vec::<&String>::new());
    assert!(found.len() > 10, "{found:?}");
}

#[test]
fn the_two_lists_do_not_overlap_and_name_only_fields_the_contract_has() {
    let tree = tree();
    let mut found = BTreeSet::new();
    for command in tree.model().commands() {
        unsigned_64_fields(command.output_schema(), &mut found);
        unsigned_64_fields(command.input_schema(), &mut found);
    }

    for name in ADDRESS_FIELDS {
        assert!(!COUNT_FIELDS.contains(&name), "{name} is in both lists");
        assert!(
            found.contains(name),
            "{name} is no 64-bit field of the contract"
        );
    }
    for name in COUNT_FIELDS {
        assert!(
            found.contains(name),
            "{name} is no 64-bit field of the contract"
        );
    }
}
