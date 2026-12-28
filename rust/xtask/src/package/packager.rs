use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use cargo_metadata::{CargoOpt, MetadataCommand, TargetKind};
use precision_binary_model::InputIdentity;
use precision_build_provenance::constants::{
    BUILD_IDENTITY_COMMAND, BUILD_INSTANCE_BYTES, BUILD_INSTANCE_INPUT, LINUX_TARGET,
    WINDOWS_TARGET,
};
use precision_build_provenance::{BuildIdentity, BuildInstance, BuildProvenance, BuildTarget};
use precision_project_format::{decode_record, encode_record};
use serde::Deserialize;

use super::artifact_selection::ArtifactSelection;
use super::constants::{
    BUILD_DIRECTORY, COMPILATION_PREFIX, MANIFEST_FILE, RECIPE_KEY, STAGING_DIRECTORY,
    TARGET_DIRECTORY, TRANSACTION_PREFIX,
};
use super::manifest::{Finalization, PackageManifest};
use super::{CargoName, PackageError, PackageRequest};
use crate::{CargoRunner, WorkspaceFiles};

/// Builds and executes one native production artifact, then atomically publishes its complete bundle.
///
/// # Errors
///
/// Typed transaction failures leave no visible partial bundle.
pub fn package(
    files: &WorkspaceFiles,
    runner: &CargoRunner,
    request: PackageRequest<'_>,
) -> Result<PathBuf, PackageError> {
    let PackageRequest {
        output,
        target,
        profile,
        features,
        no_default_features,
    } = request;
    let native = native_target()?;
    let target = target.unwrap_or(&native);
    if target != &native {
        return Err(PackageError::CrossTarget {
            requested: target.clone(),
            native,
        });
    }
    let instance = issue_instance(getrandom::fill)?;
    tracing::info!(%instance, %target, %profile, "production package transaction started");
    create_directory(output)?;
    let output = canonical(output)?;
    let transaction = tempfile::Builder::new()
        .prefix(TRANSACTION_PREFIX)
        .tempdir_in(&output)
        .map_err(|source| io_failure(&output, source))?;
    let compilation_directory = tempfile::Builder::new()
        .prefix(COMPILATION_PREFIX)
        .tempdir()
        .map_err(|source| io_failure(&std::env::temp_dir(), source))?;
    let target_directory = compilation_directory.path().join(TARGET_DIRECTORY);
    let build_directory = compilation_directory.path().join(BUILD_DIRECTORY);
    let stage = transaction.path().join(STAGING_DIRECTORY);
    create_directory(&target_directory)?;
    create_directory(&build_directory)?;
    create_directory(&stage)?;

    let compilation = Compilation::builder()
        .files(files)
        .runner(runner)
        .request(request)
        .target(target)
        .instance(instance)
        .target_directory(&target_directory)
        .build_directory(&build_directory)
        .build();
    let (metadata, recipe, manifest_path) = compilation.metadata()?;
    let artifact = compilation.build(&metadata, &recipe, &manifest_path)?;
    let executable = artifact
        .executable
        .as_ref()
        .ok_or(PackageError::ArtifactMissing)?
        .as_std_path();
    let executable = canonical(executable)?;
    if !executable.starts_with(canonical(&target_directory)?) {
        return Err(PackageError::ArtifactOutside { path: executable });
    }
    let identity = BuildIdentity::builder()
        .target(target.clone())
        .provenance(BuildProvenance::Complete(instance))
        .build();
    validate_executing_identity(&executable, &identity)?;
    let filename = executable
        .file_name()
        .ok_or_else(|| PackageError::ArtifactFilename {
            path: executable.clone(),
        })?;
    let staged_executable = stage.join(filename);
    let final_sha256 = finalize_copy(&executable, &staged_executable, &identity)?;
    let lockfile_sha256 = content_identity(&files.root().join("Cargo.lock"))?;
    let provenance = PackageManifest::builder()
        .identity(&identity)
        .executable(Path::new(filename))
        .final_sha256(final_sha256)
        .requested_profile(profile)
        .requested_features(features)
        .default_features(!no_default_features)
        .compiler_artifact(&artifact)
        .workspace_resolution(&metadata)
        .lockfile_sha256(lockfile_sha256)
        .finalization(Finalization::CopyWithPermissions)
        .build();
    let encoded = encode_record(&provenance).map_err(PackageError::ManifestEncoding)?;
    let manifest = stage.join(MANIFEST_FILE);
    fs::write(&manifest, encoded).map_err(|source| io_failure(&manifest, source))?;
    let published = output.join(instance.to_string());
    fs::rename(&stage, &published).map_err(|source| io_failure(&published, source))?;
    tracing::info!(path = %published.display(), %final_sha256, "complete production bundle published");
    Ok(published)
}

fn issue_instance(
    fill: impl FnOnce(&mut [u8]) -> Result<(), getrandom::Error>,
) -> Result<BuildInstance, PackageError> {
    let mut bytes = [0; BUILD_INSTANCE_BYTES];
    fill(&mut bytes).map_err(PackageError::Entropy)?;
    Ok(BuildInstance::from_random_bytes(bytes))
}

fn finalize_copy(
    executable: &Path,
    destination: &Path,
    identity: &BuildIdentity,
) -> Result<InputIdentity, PackageError> {
    fs::copy(executable, destination).map_err(|source| io_failure(destination, source))?;
    validate_executing_identity(destination, identity)?;
    content_identity(destination)
}

fn native_target() -> Result<BuildTarget, PackageError> {
    if cfg!(all(
        target_arch = "x86_64",
        target_os = "windows",
        target_env = "msvc"
    )) {
        Ok(BuildTarget::new(WINDOWS_TARGET)?)
    } else if cfg!(all(
        target_arch = "x86_64",
        target_os = "linux",
        target_env = "gnu"
    )) {
        Ok(BuildTarget::new(LINUX_TARGET)?)
    } else {
        Err(PackageError::UnsupportedHost)
    }
}

fn validate_executing_identity(path: &Path, expected: &BuildIdentity) -> Result<(), PackageError> {
    let diagnostic = Command::new(path)
        .arg(BUILD_IDENTITY_COMMAND)
        .stdin(Stdio::null())
        .output()
        .map_err(|source| PackageError::DiagnosticLaunch {
            path: path.to_path_buf(),
            source,
        })?;
    if !diagnostic.status.success() {
        return Err(PackageError::DiagnosticExit {
            path: path.to_path_buf(),
            status: diagnostic.status,
            stderr: diagnostic.stderr,
        });
    }
    let found: BuildIdentity =
        decode_record(&diagnostic.stdout).map_err(|source| PackageError::DiagnosticRecord {
            path: path.to_path_buf(),
            source,
        })?;
    if &found != expected {
        return Err(PackageError::DiagnosticIdentity {
            path: path.to_path_buf(),
            expected: Box::new(expected.clone()),
            found: Box::new(found),
        });
    }
    Ok(())
}

fn create_directory(path: &Path) -> Result<(), PackageError> {
    fs::create_dir_all(path).map_err(|source| io_failure(path, source))
}

fn canonical(path: &Path) -> Result<PathBuf, PackageError> {
    fs::canonicalize(path).map_err(|source| io_failure(path, source))
}

fn content_identity(path: &Path) -> Result<InputIdentity, PackageError> {
    fs::read(path)
        .map(|content| InputIdentity::of_content(&content))
        .map_err(|source| io_failure(path, source))
}

fn io_failure(path: &Path, source: std::io::Error) -> PackageError {
    PackageError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    package: CargoName,
    binary: CargoName,
    manifest: PathBuf,
}

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, bon::Builder)]
struct Compilation<'a> {
    files: &'a WorkspaceFiles,
    runner: &'a CargoRunner,
    request: PackageRequest<'a>,
    target: &'a BuildTarget,
    instance: BuildInstance,
    target_directory: &'a Path,
    build_directory: &'a Path,
}

impl Compilation<'_> {
    fn metadata(&self) -> Result<(cargo_metadata::Metadata, Recipe, PathBuf), PackageError> {
        let Self {
            files,
            runner,
            request,
            target,
            target_directory,
            build_directory,
            ..
        } = *self;
        let PackageRequest {
            features,
            no_default_features,
            ..
        } = request;
        let workspace = MetadataCommand::new()
            .cargo_path(runner.program())
            .manifest_path(files.manifest())
            .env("CARGO_TARGET_DIR", target_directory)
            .env("CARGO_BUILD_BUILD_DIR", build_directory)
            .no_deps()
            .other_options(vec!["--locked".into()])
            .exec()?;
        let recipe = workspace
            .workspace_metadata
            .get(RECIPE_KEY)
            .ok_or(PackageError::RecipeMissing)?;
        let recipe: Recipe =
            serde_json::from_value(recipe.clone()).map_err(PackageError::RecipeMalformed)?;
        let manifest_path = canonical(&files.root().join(&recipe.manifest))?;
        let mut metadata_command = MetadataCommand::new();
        metadata_command
            .cargo_path(runner.program())
            .manifest_path(&manifest_path)
            .env("CARGO_TARGET_DIR", target_directory)
            .env("CARGO_BUILD_BUILD_DIR", build_directory)
            .other_options(vec![
                "--locked".into(),
                "--filter-platform".into(),
                target.to_string(),
            ]);
        if no_default_features {
            metadata_command.features(CargoOpt::NoDefaultFeatures);
        }
        if !features.is_empty() {
            metadata_command.features(CargoOpt::SomeFeatures(
                features.iter().map(ToString::to_string).collect(),
            ));
        }
        let metadata = metadata_command.exec()?;
        Ok((metadata, recipe, manifest_path))
    }

    fn build(
        &self,
        metadata: &cargo_metadata::Metadata,
        recipe: &Recipe,
        manifest: &Path,
    ) -> Result<cargo_metadata::Artifact, PackageError> {
        let manifest_path = manifest.to_path_buf();
        let package = metadata
            .packages
            .iter()
            .find(|package| {
                package.name.as_str() == recipe.package.as_str()
                    && metadata.workspace_members.contains(&package.id)
            })
            .ok_or_else(|| PackageError::PackageMissing {
                manifest: manifest_path.clone(),
            })?;
        if canonical(package.manifest_path.as_std_path())? != manifest_path {
            return Err(PackageError::PackageMissing {
                manifest: manifest_path,
            });
        }
        let binary = package
            .targets
            .iter()
            .find(|binary| {
                binary.name == recipe.binary.as_str() && binary.kind == [TargetKind::Bin]
            })
            .ok_or_else(|| PackageError::BinaryMissing {
                binary: recipe.binary.clone(),
            })?;
        let mut expected_features = metadata
            .resolve
            .as_ref()
            .and_then(|resolution| resolution.nodes.iter().find(|node| node.id == package.id))
            .map(|node| {
                node.features
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
            })
            .ok_or_else(|| PackageError::ResolutionMissing {
                package: package.id.clone(),
            })?;
        expected_features.sort();
        let compiler = self.compile(recipe, &manifest_path)?;
        let artifact = ArtifactSelection::builder()
            .package_id(&package.id)
            .manifest_path(package.manifest_path.as_std_path())
            .target(binary)
            .features(&expected_features)
            .build()
            .select(&compiler.stdout)?;
        Ok(artifact)
    }
}

impl Compilation<'_> {
    fn compile(
        &self,
        recipe: &Recipe,
        manifest_path: &Path,
    ) -> Result<std::process::Output, PackageError> {
        let Self {
            files,
            runner,
            request,
            target,
            instance,
            target_directory,
            build_directory,
        } = *self;
        let PackageRequest {
            profile,
            features,
            no_default_features,
            ..
        } = request;
        let mut command = Command::new(runner.program());
        command
            .current_dir(files.root())
            .arg("build")
            .arg("--manifest-path")
            .arg(manifest_path)
            .arg("--target-dir")
            .arg(target_directory)
            .arg("--target")
            .arg(target.as_str())
            .arg("--profile")
            .arg(profile.as_str())
            .arg("--package")
            .arg(recipe.package.as_str())
            .arg("--bin")
            .arg(recipe.binary.as_str())
            .arg("--message-format=json-render-diagnostics")
            .arg("--locked")
            .env(BUILD_INSTANCE_INPUT, instance.to_string())
            .env("CARGO_TARGET_DIR", target_directory)
            .env("CARGO_BUILD_BUILD_DIR", build_directory)
            .env("RUSTC_WRAPPER", "")
            .env("RUSTC_WORKSPACE_WRAPPER", "")
            .stdin(Stdio::null())
            .stderr(Stdio::inherit());
        if no_default_features {
            command.arg("--no-default-features");
        }
        if !features.is_empty() {
            command.arg("--features").arg(
                features
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        let compiler = command.output().map_err(PackageError::CompilerLaunch)?;
        if !compiler.status.success() {
            let message_error = super::compiler_messages::compiler_messages(&compiler.stdout).err();
            return Err(PackageError::CompilerExit {
                status: compiler.status,
                stdout: compiler.stdout,
                message_error,
            });
        }
        Ok(compiler)
    }
}
