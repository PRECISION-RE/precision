use precision_contract_projection::{EffectClass, Idempotency};

/// Exact operation identity and metadata required by every public surface.
#[derive(Debug, Clone, Copy)]
pub struct OperationRequirement {
    /// Full protobuf service and method name.
    pub method: &'static str,
    /// Full Connect method path.
    pub path: &'static str,
    /// Discoverable command name.
    pub cli_name: &'static str,
    /// Actual operation effect class.
    pub effect: EffectClass,
    /// Declared repeat effect contract.
    pub idempotency: Idempotency,
    /// Whether the surface supports a long operation.
    pub long_running: bool,
}

/// Complete public operation requirements independent of generated descriptors.
pub const OPERATION_REQUIREMENTS: &[OperationRequirement] = &[
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.SetSourceActivation",
        path: "/precision.annotation.v1.AnnotationService/SetSourceActivation",
        cli_name: "set-source-activation",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.ResolveConflict",
        path: "/precision.annotation.v1.AnnotationService/ResolveConflict",
        cli_name: "resolve-conflict",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.AcknowledgeConflict",
        path: "/precision.annotation.v1.AnnotationService/AcknowledgeConflict",
        cli_name: "acknowledge-conflict",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.GetArbitrationPolicy",
        path: "/precision.annotation.v1.AnnotationService/GetArbitrationPolicy",
        cli_name: "get-arbitration-policy",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.OverrideArbitrationPolicy",
        path: "/precision.annotation.v1.AnnotationService/OverrideArbitrationPolicy",
        cli_name: "override-arbitration-policy",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.DecideFact",
        path: "/precision.annotation.v1.AnnotationService/DecideFact",
        cli_name: "decide-fact",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.GetFacts",
        path: "/precision.annotation.v1.AnnotationService/GetFacts",
        cli_name: "get-facts",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.GetClaims",
        path: "/precision.annotation.v1.AnnotationService/GetClaims",
        cli_name: "get-claims",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.RetractClaim",
        path: "/precision.annotation.v1.AnnotationService/RetractClaim",
        cli_name: "retract-claim",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.AnalysisService.AnalyzeStatic",
        path: "/precision.analysis.v1.AnalysisService/AnalyzeStatic",
        cli_name: "analyze-static",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: true,
    },
    OperationRequirement {
        method: "precision.query.v1.QueryService.ListFunctions",
        path: "/precision.query.v1.QueryService/ListFunctions",
        cli_name: "list-functions",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.query.v1.QueryService.SearchStrings",
        path: "/precision.query.v1.QueryService/SearchStrings",
        cli_name: "search-strings",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.query.v1.QueryService.ReferencesTo",
        path: "/precision.query.v1.QueryService/ReferencesTo",
        cli_name: "references-to",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.query.v1.QueryService.ReferencesFrom",
        path: "/precision.query.v1.QueryService/ReferencesFrom",
        cli_name: "references-from",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.query.v1.QueryService.DisassembleFunction",
        path: "/precision.query.v1.QueryService/DisassembleFunction",
        cli_name: "disassemble-function",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.query.v1.QueryService.DisassembleRange",
        path: "/precision.query.v1.QueryService/DisassembleRange",
        cli_name: "disassemble-range",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.query.v1.QueryService.ContainingFunction",
        path: "/precision.query.v1.QueryService/ContainingFunction",
        cli_name: "containing-function",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.operation.v1.TaskService.GetTask",
        path: "/precision.operation.v1.TaskService/GetTask",
        cli_name: "task",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.operation.v1.TaskService.CancelTask",
        path: "/precision.operation.v1.TaskService/CancelTask",
        cli_name: "task-cancel",
        effect: EffectClass::Control,
        idempotency: Idempotency::Idempotent,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.operation.v1.TaskService.ListTasks",
        path: "/precision.operation.v1.TaskService/ListTasks",
        cli_name: "tasks",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.AnalysisService.LoadInput",
        path: "/precision.analysis.v1.AnalysisService/LoadInput",
        cli_name: "load",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: true,
    },
    OperationRequirement {
        method: "precision.analysis.v1.AnalysisService.ListSections",
        path: "/precision.analysis.v1.AnalysisService/ListSections",
        cli_name: "sections",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.AnalysisService.ListImports",
        path: "/precision.analysis.v1.AnalysisService/ListImports",
        cli_name: "imports",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.AnalysisService.ListExports",
        path: "/precision.analysis.v1.AnalysisService/ListExports",
        cli_name: "exports",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.AnalysisService.ListRelocations",
        path: "/precision.analysis.v1.AnalysisService/ListRelocations",
        cli_name: "relocations",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.AnalysisService.GetTlsDirectory",
        path: "/precision.analysis.v1.AnalysisService/GetTlsDirectory",
        cli_name: "tls-callbacks",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.AnalysisService.GetLoadConfiguration",
        path: "/precision.analysis.v1.AnalysisService/GetLoadConfiguration",
        cli_name: "load-configuration",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.AnalysisService.DisassembleLinear",
        path: "/precision.analysis.v1.AnalysisService/DisassembleLinear",
        cli_name: "disassemble-linear",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: true,
    },
    OperationRequirement {
        method: "precision.analysis.v1.AnalysisService.CompareDecoders",
        path: "/precision.analysis.v1.AnalysisService/CompareDecoders",
        cli_name: "compare-decoders",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: true,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.RenameFunction",
        path: "/precision.annotation.v1.AnnotationService/RenameFunction",
        cli_name: "rename-function",
        effect: EffectClass::Write,
        idempotency: Idempotency::Unknown,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.CommentAddress",
        path: "/precision.annotation.v1.AnnotationService/CommentAddress",
        cli_name: "comment-address",
        effect: EffectClass::Write,
        idempotency: Idempotency::Unknown,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.Undo",
        path: "/precision.annotation.v1.AnnotationService/Undo",
        cli_name: "undo",
        effect: EffectClass::Revert,
        idempotency: Idempotency::Unknown,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.Redo",
        path: "/precision.annotation.v1.AnnotationService/Redo",
        cli_name: "redo",
        effect: EffectClass::Revert,
        idempotency: Idempotency::Unknown,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.GetAnnotations",
        path: "/precision.annotation.v1.AnnotationService/GetAnnotations",
        cli_name: "annotations",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.GetExaminedEvidence",
        path: "/precision.annotation.v1.AnnotationService/GetExaminedEvidence",
        cli_name: "examined-evidence",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.annotation.v1.AnnotationService.ListConflicts",
        path: "/precision.annotation.v1.AnnotationService/ListConflicts",
        cli_name: "conflicts",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.project.v1.ProjectService.Checkpoint",
        path: "/precision.project.v1.ProjectService/Checkpoint",
        cli_name: "checkpoint",
        effect: EffectClass::Version,
        idempotency: Idempotency::Unknown,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.project.v1.ProjectService.GetStatus",
        path: "/precision.project.v1.ProjectService/GetStatus",
        cli_name: "status",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.GetNativeAnalysisStatus",
        path: "/precision.analysis.v1.NativeAnalysisService/GetNativeAnalysisStatus",
        cli_name: "analysis-status",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.ListNativeNamespacesFromSource",
        path: "/precision.analysis.v1.NativeAnalysisService/ListNativeNamespacesFromSource",
        cli_name: "list-native-namespaces",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.ListNativeNamespaceClaimsFromSource",
        path: "/precision.analysis.v1.NativeAnalysisService/ListNativeNamespaceClaimsFromSource",
        cli_name: "list-native-namespace-claims",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.ListNativeClaimOwners",
        path: "/precision.analysis.v1.NativeAnalysisService/ListNativeClaimOwners",
        cli_name: "list-native-claim-owners",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.ListNativeInvocations",
        path: "/precision.analysis.v1.NativeAnalysisService/ListNativeInvocations",
        cli_name: "list-native-invocations",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.ListNativeNamespaceEvidenceFromSource",
        path: "/precision.analysis.v1.NativeAnalysisService/ListNativeNamespaceEvidenceFromSource",
        cli_name: "list-native-namespace-evidence",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.ListNativeSelections",
        path: "/precision.analysis.v1.NativeAnalysisService/ListNativeSelections",
        cli_name: "list-native-selections",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.ProduceNativeAnalysis",
        path: "/precision.analysis.v1.NativeAnalysisService/ProduceNativeAnalysis",
        cli_name: "produce-native-analysis",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: true,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.SelectNativeAnalysis",
        path: "/precision.analysis.v1.NativeAnalysisService/SelectNativeAnalysis",
        cli_name: "select-native-analysis",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.DeselectNativeAnalysis",
        path: "/precision.analysis.v1.NativeAnalysisService/DeselectNativeAnalysis",
        cli_name: "deselect-native-analysis",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.ConfirmDriftedNativeAnalysis",
        path: "/precision.analysis.v1.NativeAnalysisService/ConfirmDriftedNativeAnalysis",
        cli_name: "confirm-drifted-native-analysis",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.ConfirmRecoveredNativeAnalysis",
        path: "/precision.analysis.v1.NativeAnalysisService/ConfirmRecoveredNativeAnalysis",
        cli_name: "confirm-recovered-native-analysis",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.store.v1.StoreLifecycleService.GetStoreAdmission",
        path: "/precision.store.v1.StoreLifecycleService/GetStoreAdmission",
        cli_name: "get-store-admission",
        effect: EffectClass::Read,
        idempotency: Idempotency::NoSideEffects,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.store.v1.StoreLifecycleService.LiftStoreLayout",
        path: "/precision.store.v1.StoreLifecycleService/LiftStoreLayout",
        cli_name: "lift-store-layout",
        effect: EffectClass::Discard,
        idempotency: Idempotency::Unknown,
        long_running: false,
    },
    OperationRequirement {
        method: "precision.analysis.v1.NativeAnalysisService.RecomputeSelectedAnalysisWithResponseBudget",
        path: "/precision.analysis.v1.NativeAnalysisService/RecomputeSelectedAnalysisWithResponseBudget",
        cli_name: "recompute-selected-analysis",
        effect: EffectClass::Write,
        idempotency: Idempotency::Idempotent,
        long_running: true,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn requirements_have_unique_full_methods_paths_and_command_names() {
        assert_eq!(
            OPERATION_REQUIREMENTS
                .iter()
                .map(|row| row.method)
                .collect::<BTreeSet<_>>()
                .len(),
            OPERATION_REQUIREMENTS.len()
        );
        assert_eq!(
            OPERATION_REQUIREMENTS
                .iter()
                .map(|row| row.path)
                .collect::<BTreeSet<_>>()
                .len(),
            OPERATION_REQUIREMENTS.len()
        );
        assert_eq!(
            OPERATION_REQUIREMENTS
                .iter()
                .map(|row| row.cli_name)
                .collect::<BTreeSet<_>>()
                .len(),
            OPERATION_REQUIREMENTS.len()
        );
        for row in OPERATION_REQUIREMENTS {
            assert_eq!(
                row.path.strip_prefix('/').unwrap().replacen('/', ".", 1),
                row.method
            );
        }
    }
}
