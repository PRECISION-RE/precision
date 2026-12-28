/// Effect field of registry options.
pub(super) const EFFECT_OPTION: &str = "effect";

/// Command name field of registry options.
pub(super) const CLI_NAME_OPTION: &str = "cli_name";

/// MCP exposure field of registry options.
pub(super) const MCP_OPTION: &str = "mcp";

/// Packages whose messages declare no origin of text: the descriptor and rule vocabularies, and the registry
/// options themselves.
pub(super) const UNDECLARING_PACKAGES: [&str; 3] =
    ["google.protobuf.", "buf.validate.", "precision.registry."];

/// The rules that fix the texts of a field, as family and rule: a pattern or a closed list.
pub(super) const CLOSING_RULES: [(&str, &str); 6] = [
    ("string", "pattern"),
    ("string", "in"),
    ("string", "const"),
    ("bytes", "pattern"),
    ("bytes", "in"),
    ("bytes", "const"),
];
