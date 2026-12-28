//! Constants of the purity probe.

/// Dependency edges that reach the compiled artifacts: runtime and build-script dependencies.
pub(super) const COMPILED_EDGE_KINDS: &str = "normal,build";

/// Format of a package in `cargo tree` output: name, version and source.
pub(super) const TREE_PACKAGE_FORMAT: &str = "{p}";

/// Characters of an unparsable `cargo tree` line kept in an error.
pub(super) const MAX_ECHOED_LINE_CHARS: usize = 256;
