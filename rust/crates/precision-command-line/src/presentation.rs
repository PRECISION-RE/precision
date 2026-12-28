use serde_json::Value;

use crate::constants::{ADDRESS_DIGITS, ADDRESS_FIELDS, HEXADECIMAL_PREFIX};
use crate::error::CommandLineError;

/// How the answer of an operation is shown.
#[derive(Debug, Clone, Copy)]
pub struct Presentation;

impl Presentation {
    /// The answer as indented JSON in which the addresses are written in hexadecimal.
    ///
    /// The wire writes a 64-bit value as a decimal string. Here the fields that are addresses or offsets show as
    /// `0x` followed by the digits, padded to eight; every other value stays as the server wrote it.
    ///
    /// # Errors
    ///
    /// [`CommandLineError::MalformedAnswer`] when `answer` is not JSON.
    pub fn hexadecimal(answer: &str) -> Result<String, CommandLineError> {
        let mut value: Value =
            serde_json::from_str(answer).map_err(CommandLineError::MalformedAnswer)?;
        Self::rewrite(&mut value, false);
        serde_json::to_string_pretty(&value).map_err(CommandLineError::AnswerNotWritable)
    }

    /// Rewrites the decimal strings under the address fields; `inside` is true under such a field.
    fn rewrite(value: &mut Value, inside: bool) {
        match value {
            Value::Object(entries) => {
                for (name, entry) in entries.iter_mut() {
                    Self::rewrite(entry, ADDRESS_FIELDS.contains(&name.as_str()));
                }
            }
            Value::Array(items) => {
                for item in items {
                    Self::rewrite(item, inside);
                }
            }
            Value::String(text) if inside => {
                if let Ok(number) = text.parse::<u64>() {
                    *text = format!("{HEXADECIMAL_PREFIX}{number:0ADDRESS_DIGITS$x}");
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Presentation;

    #[test]
    fn constraint_body_starts_are_hexadecimal_and_lengths_stay_decimal() {
        let shown = Presentation::hexadecimal(r#"{"constraint":{"functionOverlap":{"functions":[{"element":{"address":"4096"},"ranges":[{"start":"4096","length":"8"},{"start":"12288","length":"4"}]}]}}}"#).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&shown).unwrap();
        let function = &parsed["constraint"]["functionOverlap"]["functions"][0];
        assert_eq!(function["element"]["address"], "0x00001000");
        assert_eq!(function["ranges"][0]["start"], "0x00001000");
        assert_eq!(function["ranges"][1]["start"], "0x00003000");
        assert_eq!(function["ranges"][0]["length"], "8");
    }

    #[test]
    fn the_functions_holding_a_source_are_hexadecimal_and_the_counts_of_a_summary_are_not() {
        let shown = Presentation::hexadecimal(
            r#"{"containingFunctions":["4198400"],"summary":{"functionCount":"5389"}}"#,
        )
        .unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&shown).unwrap();
        assert_eq!(parsed["containingFunctions"][0], "0x00401000");
        assert_eq!(parsed["summary"]["functionCount"], "5389");
    }

    #[test]
    fn exception_addresses_are_hexadecimal_while_states_remain_signed() {
        let shown = Presentation::hexadecimal(r#"{"unwindMap":"4202560","tryMap":"4202592","ipMap":"4202600","handlerArray":"4202624","action":"4198432","handler":"4198464","toState":-1}"#).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&shown).unwrap();
        assert_eq!(parsed["unwindMap"], "0x00402040");
        assert_eq!(parsed["tryMap"], "0x00402060");
        assert_eq!(parsed["handlerArray"], "0x00402080");
        assert_eq!(parsed["action"], "0x00401020");
        assert_eq!(parsed["handler"], "0x00401040");
        assert_eq!(parsed["toState"], -1);
    }

    #[test]
    fn the_address_fields_are_shown_in_hexadecimal_and_the_others_stay_decimal() {
        let shown = Presentation::hexadecimal(
            r#"{"imageBase":"4194304","relocationCount":"12","sections":[{"startAddress":"4198400","name":".text"}]}"#,
        )
        .unwrap();

        assert!(shown.contains("\"imageBase\": \"0x00400000\""), "{shown}");
        assert!(shown.contains("\"relocationCount\": \"12\""), "{shown}");
        assert!(
            shown.contains("\"startAddress\": \"0x00401000\""),
            "{shown}"
        );
        assert!(shown.contains("\".text\""), "{shown}");
    }

    #[test]
    fn a_list_of_addresses_is_shown_in_hexadecimal_item_by_item() {
        let shown =
            Presentation::hexadecimal(r#"{"directory":{"callbacks":["4198656","4198912"]}}"#)
                .unwrap();

        assert!(
            shown.contains("0x00401100") && shown.contains("0x00401200"),
            "{shown}"
        );
    }

    #[test]
    fn a_name_that_looks_like_a_number_under_another_field_is_left_alone() {
        let shown = Presentation::hexadecimal(r#"{"name":"4198400"}"#).unwrap();

        assert!(shown.contains("\"4198400\""), "{shown}");
    }

    #[test]
    fn text_that_is_not_json_is_refused() {
        assert!(Presentation::hexadecimal("not json").is_err());
    }
    #[test]
    fn abi_bit_counts_stack_offsets_and_cleanup_remain_decimal() {
        let source = r#"{"address":"4096","storage":{"size":"128","pieces":[{"valueOffset":"32","register":{"offset":"8","size":"16"}},{"stack":{"offset":"-9223372036854775808","size":"64"}}]},"stackCleanup":"18446744073709551615"}"#;
        let shown = Presentation::hexadecimal(source).unwrap();
        let mut expected: serde_json::Value = serde_json::from_str(source).unwrap();
        expected["address"] = serde_json::Value::String("0x00001000".to_owned());
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&shown).unwrap(),
            expected
        );
    }

    #[test]
    fn type_widths_and_bit_positions_stay_decimal_beside_full_width_addresses() {
        let source = r#"{"address":"18446744073709551615","bits":"18446744073709551615","field":{"end":"128","minimumSize":"64"},"entrySize":"16","leftBits":"8","rightBits":"32","parameterCount":"2"}"#;
        let mut expected: serde_json::Value = serde_json::from_str(source).unwrap();
        expected["address"] = serde_json::Value::String("0xffffffffffffffff".to_owned());
        let shown = Presentation::hexadecimal(source).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&shown).unwrap(),
            expected
        );
    }
}
