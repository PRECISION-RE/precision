//! Keywords and patterns of the JSON Schema projection.

/// Dialect the projection publishes.
pub(super) const DIALECT: &str = "https://json-schema.org/draft/2020-12/schema";

/// Prefix of the full names of the well-known protobuf types.
pub(super) const WELL_KNOWN_PREFIX: &str = "google.protobuf.";

/// Full name of the well-known message with no field.
pub(super) const EMPTY_MESSAGE: &str = "google.protobuf.Empty";

/// Pattern of a signed 64-bit integer written in decimal, as `ProtoJSON` writes it.
pub(super) const SIGNED_DECIMAL_PATTERN: &str = "^-?[0-9]+$";

/// Pattern of an unsigned 64-bit integer written in decimal, as `ProtoJSON` writes it.
pub(super) const UNSIGNED_DECIMAL_PATTERN: &str = "^[0-9]+$";

/// Longest text of a signed 64-bit integer in decimal: `-9223372036854775808`.
pub(super) const MAX_SIGNED_64_CHARACTERS: u64 = 20;

/// Longest text of an unsigned 64-bit integer in decimal: `18446744073709551615`.
pub(super) const MAX_UNSIGNED_64_CHARACTERS: u64 = 20;

/// Texts `ProtoJSON` writes for the floating-point values JSON cannot carry.
pub(super) const NON_FINITE_NUMBERS: [&str; 3] = ["NaN", "Infinity", "-Infinity"];

/// Texts `ProtoJSON` writes for the keys of a map with boolean keys.
pub(super) const BOOLEAN_KEYS: [&str; 2] = ["true", "false"];

/// Vendor keyword of a text the product did not write all of, holding the name of its origin.
pub const TEXT_ORIGIN_KEYWORD: &str = "x-text-origin";

/// Vendor keyword listing the rules the server enforces on a value and the schema only describes.
pub(super) const SERVER_ENFORCED_KEYWORD: &str = "x-server-enforced";

/// Characters of padded base64 that carry three bytes.
pub(super) const BYTES_PER_BASE64_GROUP: u64 = 3;

/// Characters of padded base64 that carry one group of bytes.
pub(super) const BASE64_CHARACTERS_PER_GROUP: u64 = 4;
