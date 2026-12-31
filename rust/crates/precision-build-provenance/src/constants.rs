/// System-random bytes in one independent artifact-producing transaction.
pub const BUILD_INSTANCE_BYTES: usize = 32;
/// Lowercase hexadecimal bytes encoding one complete build instance.
pub const BUILD_INSTANCE_HEX_BYTES: usize = BUILD_INSTANCE_BYTES * 2;
/// Child-scoped, tracked packaging input consumed by the application build script.
pub const BUILD_INSTANCE_INPUT: &str = "PRECISION_PACKAGE_BUILD_INSTANCE";
/// Canonical application compile-time provenance record.
pub const COMPILED_BUILD_IDENTITY: &str = "PRECISION_COMPILED_BUILD_IDENTITY";
/// Side-effect-free application diagnostic selecting the executed identity owner.
pub const BUILD_IDENTITY_COMMAND: &str = "build-identity";
/// Namespace of the digest of its own executable, which identifies a build without a complete marker.
pub const EXECUTABLE_ARTIFACT_NAMESPACE: &str = "precision.executable.sha256.v1";
/// Native Windows host supported by the production package verifier.
pub const WINDOWS_TARGET: &str = "x86_64-pc-windows-msvc";
/// Native Linux host supported by the production package verifier.
pub const LINUX_TARGET: &str = "x86_64-unknown-linux-gnu";
/// Bound on an actual compiler target name.
pub(crate) const MAX_TARGET_BYTES: usize = 256;
/// Namespace of the compiled build-instance discriminator.
pub(crate) const ARTIFACT_NAMESPACE: &str = "precision.package.instance.v1";
