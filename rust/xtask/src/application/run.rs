use super::error::ApplicationError;
use super::gate_outcome::GateOutcome;
use crate::bindings::BindingsRegisterGate;
use crate::cargo::CargoRunner;
use crate::cli::{CommandLine, GateCommand};
use crate::contract_compatibility::ContractCompatibilityGate;
use crate::deps_fresh::DepsFreshGate;
use crate::purity::PurityProbe;
use crate::workspace::WorkspaceFiles;

/// Runs the gate `command_line` selects.
///
/// # Errors
///
/// [`ApplicationError`] when the gate cannot run; a gate that runs and fails is a failed outcome.
pub fn run(command_line: &CommandLine) -> Result<GateOutcome, ApplicationError> {
    let files = WorkspaceFiles::new(&command_line.workspace_root);
    let runner = CargoRunner::from_environment();
    match &command_line.command {
        GateCommand::AnalysisSemantics => crate::NativeSemanticsGate::new(&files, &runner)
            .check()
            .map_err(Into::into),
        GateCommand::AnalysisSemanticsBaseline => crate::NativeSemanticsGate::new(&files, &runner)
            .write_baseline()
            .map_err(Into::into),
        GateCommand::Package(arguments) => {
            let request = crate::package::PackageRequest::builder()
                .output(&arguments.output)
                .maybe_target(arguments.target.as_ref())
                .profile(&arguments.profile)
                .features(&arguments.features)
                .no_default_features(arguments.no_default_features)
                .build();
            let published = crate::package::package(&files, &runner, request)?;
            Ok(GateOutcome::new(
                true,
                format!("production bundle: {}", published.display()),
            ))
        }
        GateCommand::DepsFresh(arguments) => {
            let report = DepsFreshGate::new(&files, &runner).run(!arguments.no_refresh)?;
            Ok(GateOutcome::new(report.passed(), report.to_string()))
        }
        GateCommand::Purity => {
            let purity = PurityProbe::new(&files, &runner).run()?;
            let register = BindingsRegisterGate::new(&files, &runner).run()?;
            Ok(GateOutcome::new(
                purity.passed() && register.passed(),
                format!("{purity}{register}"),
            ))
        }
        GateCommand::BindingsRegister => {
            let report = BindingsRegisterGate::new(&files, &runner).run()?;
            Ok(GateOutcome::new(report.passed(), report.to_string()))
        }
        GateCommand::ContractCompatibility(arguments) => {
            let verdict =
                ContractCompatibilityGate::new(&files).check(arguments.require_baseline)?;
            Ok(GateOutcome::new(verdict.passed(), verdict.to_string()))
        }
        GateCommand::ContractBaseline(arguments) => {
            let written = ContractCompatibilityGate::new(&files)
                .write_baseline(arguments.allow_incompatible)?;
            Ok(GateOutcome::new(true, written.to_string()))
        }
        GateCommand::ProductTexts => {
            let texts = ContractCompatibilityGate::new(&files).open_product_texts()?;
            Ok(GateOutcome::new(
                true,
                texts.into_iter().map(|text| text + "\n").collect(),
            ))
        }
    }
}
