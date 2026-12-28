use serde_json::Value;

/// Unsigned integer in the command line's decimal or hexadecimal presentation.
pub(crate) fn number(text: &Value) -> u64 {
    let text = text.as_str().unwrap();
    text.strip_prefix("0x").map_or_else(
        || text.parse().unwrap(),
        |hexadecimal| u64::from_str_radix(hexadecimal, 16).unwrap(),
    )
}
