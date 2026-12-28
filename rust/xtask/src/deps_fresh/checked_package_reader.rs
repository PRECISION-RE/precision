use std::collections::{BTreeMap, HashMap, HashSet};

use cargo_metadata::{MetadataCommand, Package, PackageId};
use semver::Version;

use super::checked_package::CheckedPackage;
use super::constants::{REGISTRY_SOURCE_PREFIX, WORKSPACE_TABLE_LABEL};
use super::dependent_requirement::DependentRequirement;
use super::error::DepsFreshError;
use super::workspace_declarations::read_declared_requirements;
use super::workspace_inventory::WorkspaceInventory;
use crate::cargo::CargoRunner;
use crate::workspace::WorkspaceFiles;

struct Accumulated {
    requirements: Vec<DependentRequirement>,
    is_direct: bool,
}

fn from_registry(package: &Package) -> bool {
    package
        .source
        .as_ref()
        .is_some_and(|source| source.repr.starts_with(REGISTRY_SOURCE_PREFIX))
}

/// Registry packages of the resolved graph, with the requirements their dependents declare,
/// and the declarations of `[workspace.dependencies]` that no member uses yet.
///
/// # Errors
///
/// [`DepsFreshError`] when the metadata or the root manifest cannot be read.
pub(super) fn read_workspace_inventory(
    runner: &CargoRunner,
    files: &WorkspaceFiles,
) -> Result<WorkspaceInventory, DepsFreshError> {
    let metadata = MetadataCommand::new()
        .cargo_path(runner.program())
        .manifest_path(files.manifest())
        .other_options(vec!["--locked".to_owned()])
        .exec()?;
    let resolve = metadata
        .resolve
        .as_ref()
        .ok_or(DepsFreshError::MissingResolve)?;
    let packages: HashMap<&PackageId, &Package> = metadata
        .packages
        .iter()
        .map(|package| (&package.id, package))
        .collect();
    let members: HashSet<&PackageId> = metadata.workspace_members.iter().collect();
    let available_rust = members
        .iter()
        .map(|id| {
            packages
                .get(id)
                .and_then(|member| member.rust_version.clone())
        })
        .collect::<Option<Vec<Version>>>()
        .and_then(|versions| versions.into_iter().min());

    let mut accumulated: BTreeMap<(String, Version), Accumulated> = BTreeMap::new();
    for node in &resolve.nodes {
        let Some(dependent) = packages.get(&node.id) else {
            continue;
        };
        let dependent_is_member = members.contains(&node.id);
        for node_dependency in &node.deps {
            let Some(target) = packages.get(&node_dependency.pkg) else {
                continue;
            };
            if !from_registry(target) {
                continue;
            }
            let entry = accumulated
                .entry((target.name.to_string(), target.version.clone()))
                .or_insert_with(|| Accumulated {
                    requirements: Vec::new(),
                    is_direct: false,
                });
            entry.is_direct |= dependent_is_member;
            let label = format!("{} {}", dependent.name, dependent.version);
            for declaration in dependent
                .dependencies
                .iter()
                .filter(|declaration| *declaration.name == *target.name)
                .filter(|declaration| declaration.req.matches(&target.version))
            {
                let requirement = DependentRequirement {
                    dependent: label.clone(),
                    requirement: declaration.req.clone(),
                };
                if !entry.requirements.contains(&requirement) {
                    entry.requirements.push(requirement);
                }
            }
        }
    }

    let direct_names: HashSet<String> = accumulated
        .iter()
        .filter(|(_, entry)| entry.is_direct)
        .map(|((name, _), _)| name.clone())
        .collect();
    let mut checked: Vec<CheckedPackage> = accumulated
        .into_iter()
        .map(|((name, locked), entry)| CheckedPackage {
            name,
            locked: Some(locked),
            requirements: entry.requirements,
            is_direct: entry.is_direct,
        })
        .collect();
    for (name, requirement) in read_declared_requirements(&files.manifest())? {
        if direct_names.contains(&name) {
            continue;
        }
        checked.push(CheckedPackage {
            name,
            locked: None,
            requirements: vec![DependentRequirement {
                dependent: WORKSPACE_TABLE_LABEL.to_owned(),
                requirement,
            }],
            is_direct: true,
        });
    }
    Ok(WorkspaceInventory {
        packages: checked,
        available_rust,
    })
}
