use petgraph::algo::kosaraju_scc;
use petgraph::graphmap::DiGraphMap;

use super::error::GuardrailViolation;
use super::guardrail_report::GuardrailReport;
use crate::descriptor::{DescriptorError, DescriptorModel};

/// Reports cyclic package components across every file in the descriptor pool.
pub(super) fn check_package_imports(
    model: &DescriptorModel,
    report: &mut GuardrailReport,
) -> Result<(), DescriptorError> {
    let mut graph = DiGraphMap::<&str, ()>::new();
    for file in model.pool().files() {
        let package = file.package.as_deref().unwrap_or_default();
        graph.add_node(package);
        for dependency in &file.dependency {
            let imported = model.pool().file_by_name(dependency).ok_or_else(|| {
                DescriptorError::MissingImportedFile {
                    importer: file.name.as_deref().unwrap_or_default().to_owned(),
                    dependency: dependency.to_owned(),
                }
            })?;
            let imported_package = imported.package.as_deref().unwrap_or_default();
            if package != imported_package {
                graph.add_edge(package, imported_package, ());
            }
        }
    }
    let mut cycles: Vec<_> = kosaraju_scc(&graph)
        .into_iter()
        .filter(|component| component.len() > 1)
        .collect();
    for component in &mut cycles {
        component.sort_unstable();
    }
    cycles.sort_unstable();
    for packages in cycles {
        report.push(GuardrailViolation::PackageImportCycle {
            packages: packages.into_iter().map(str::to_owned).collect(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use buffa::Message;
    use buffa_descriptor::generated::descriptor::{FileDescriptorProto, FileDescriptorSet};

    use super::check_package_imports;
    use crate::{DescriptorError, DescriptorModel, GuardrailReport};

    #[test]
    fn an_import_absent_from_the_pool_cannot_hide_a_dependency() {
        let set = FileDescriptorSet {
            file: vec![FileDescriptorProto {
                name: Some("importer.proto".to_owned()),
                package: Some("importer".to_owned()),
                dependency: vec!["missing.proto".to_owned()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let model = DescriptorModel::from_bytes(&set.encode_to_vec()).unwrap();
        let mut report = GuardrailReport::default();

        assert!(matches!(
            check_package_imports(&model, &mut report),
            Err(DescriptorError::MissingImportedFile { importer, dependency })
                if importer == "importer.proto" && dependency == "missing.proto"
        ));
    }
}
