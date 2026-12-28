/// Full name of the extension that carries the validation rules of a field.
pub(super) const FIELD_RULES_EXTENSION: &str = "buf.validate.field";

/// Full name of the extension that carries oneof selection rules.
pub(super) const ONEOF_RULES_EXTENSION: &str = "buf.validate.oneof";

/// Name of the rule of a repeated field that holds the rules of its elements.
pub(super) const ITEMS_RULE: &str = "items";

/// Name of the rule of a map field that holds the rules of its keys.
pub(super) const KEYS_RULE: &str = "keys";

/// Name of the rule of a map field that holds the rules of its values.
pub(super) const VALUES_RULE: &str = "values";

/// Family of the rules of a repeated field.
pub(super) const REPEATED_GROUP: &str = "repeated";

/// Family of the rules of a map field.
pub(super) const MAP_GROUP: &str = "map";

/// The family of the rules that apply to a field of any type.
pub(crate) const FIELD_GROUP: &str = "field";

/// Families of numeric rules whose bounds JSON Schema compares exactly: the numbers of 32 bits and the floats.
pub(super) const BOUNDED_NUMERIC_GROUPS: [&str; 7] = [
    "float", "double", "int32", "sint32", "uint32", "fixed32", "sfixed32",
];

/// Families of numeric rules over 64-bit values, which JSON carries as decimal strings that no keyword compares.
pub(super) const WIDE_NUMERIC_GROUPS: [&str; 5] =
    ["int64", "sint64", "uint64", "fixed64", "sfixed64"];

/// Families of floating-point rules, which have the extra rule `finite`.
pub(super) const FLOATING_GROUPS: [&str; 2] = ["float", "double"];

/// Rules every numeric family has that bound the value.
pub(super) const NUMERIC_BOUNDS: [&str; 4] = ["lt", "lte", "gt", "gte"];

/// Rules every numeric family has that fix the value or a set of values.
pub(super) const NUMERIC_SETS: [&str; 3] = ["const", "in", "not_in"];

/// The rule that gives an example value, which constrains nothing and is carried as such.
pub(super) const EXAMPLE_RULE: &str = "example";

/// Rules of the `string` family that JSON Schema expresses exactly.
pub(super) const EXACT_STRING_RULES: [&str; 5] = ["const", "len", "min_len", "max_len", "in"];

/// Rules of the `string` family that only the server enforces.
pub(super) const SERVER_STRING_RULES: [&str; 31] = [
    "len_bytes",
    "min_bytes",
    "max_bytes",
    "pattern",
    "prefix",
    "suffix",
    "contains",
    "not_contains",
    "not_in",
    "email",
    "hostname",
    "ip",
    "ipv4",
    "ipv6",
    "uri",
    "uri_ref",
    "address",
    "uuid",
    "tuuid",
    "ip_with_prefixlen",
    "ipv4_with_prefixlen",
    "ipv6_with_prefixlen",
    "ip_prefix",
    "ipv4_prefix",
    "ipv6_prefix",
    "host_and_port",
    "ulid",
    "protobuf_fqn",
    "protobuf_dot_fqn",
    "well_known_regex",
    "strict",
];

/// Rules of the `bytes` family, none of which JSON Schema expresses over the decoded bytes.
pub(super) const SERVER_BYTES_RULES: [&str; 14] = [
    "const", "len", "min_len", "max_len", "pattern", "prefix", "suffix", "contains", "in",
    "not_in", "ip", "ipv4", "ipv6", "uuid",
];

/// Families that have the rules `const`, `in` and `not_in` over structured values and nothing JSON Schema compares.
pub(super) const STRUCTURED_GROUPS: [&str; 4] = ["duration", "timestamp", "field_mask", "any"];
