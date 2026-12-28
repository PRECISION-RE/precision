use precision_contract::precision::analysis::v1 as wire;
use precision_msvc::MsvcMetadataError;
use wire::__buffa::oneof::static_msvc_diagnostic;

/// Structured metadata refusal projection shared by compiler layout owners.
#[derive(Debug)]
pub(super) struct MsvcFailureMapping;

impl MsvcFailureMapping {
    pub(super) fn of(
        address: precision_binary_model::VirtualAddress,
        error: &MsvcMetadataError,
    ) -> wire::StaticMsvcDiagnostic {
        use MsvcMetadataError as E;
        use static_msvc_diagnostic::Cause;
        let cause = match error {
            E::Exception(source) => Cause::from(
                super::exception_mapping::ExceptionMapping::diagnostic(source),
            ),
            E::Unmapped { address, bytes } => Cause::from(wire::StaticMsvcUnmapped {
                address: address.get(),
                byte_count: *bytes as u64,
                ..Default::default()
            }),
            E::LocatorSignature { signature } => Cause::LocatorSignature(*signature),
            E::HierarchySignature { signature } => Cause::HierarchySignature(*signature),
            E::EmptyHierarchy => Cause::EmptyHierarchy(true),
            E::HierarchyRange {
                index,
                end,
                parent_end,
            } => Cause::from(wire::StaticMsvcHierarchyRange {
                index: *index,
                base_end_index: *end,
                parent_end_index: *parent_end,
                ..Default::default()
            }),
            E::RootMismatch { expected, actual } => Cause::from(wire::StaticMsvcRootMismatch {
                expected_address: expected.get(),
                actual_address: actual.get(),
                ..Default::default()
            }),
            E::TypeDecoration { address } => Cause::TypeDecoration(address.get()),
            E::UnterminatedName { address, maximum } => {
                Cause::from(wire::StaticMsvcUnterminatedName {
                    address: address.get(),
                    maximum_bytes: *maximum as u64,
                    ..Default::default()
                })
            }
            E::NameEncoding { address, source } => Cause::from(wire::StaticMsvcNameEncoding {
                address: address.get(),
                valid_up_to: source.utf8_error().valid_up_to() as u64,
                error_length: source.utf8_error().error_len().map(|length| length as u64),
                ..Default::default()
            }),
            E::NameValue { address, source } => Cause::from(Self::name_value(*address, source)),
            E::MissingBaseHierarchy { address } => Cause::MissingBaseHierarchy(address.get()),
            E::DeclaredStructureSize {
                address,
                limit_bytes,
                attempted_bytes,
            } => Cause::from(wire::StaticMsvcDeclaredStructureSize {
                address: address.get(),
                limit_bytes: *limit_bytes,
                attempted_bytes: *attempted_bytes,
                ..Default::default()
            }),
        };
        wire::StaticMsvcDiagnostic {
            address: address.get(),
            cause: Some(cause),
            ..Default::default()
        }
    }

    fn name_value(
        address: precision_binary_model::VirtualAddress,
        source: &precision_bounded_text::TextValueError,
    ) -> wire::StaticMsvcNameValue {
        use precision_bounded_text::TextValueError as E;
        use wire::StaticTextFailure as F;
        let (failure, label, maximum_bytes, actual_bytes) = match source {
            E::Empty { label } => (F::STATIC_TEXT_FAILURE_EMPTY, label, None, None),
            E::ControlCharacter { label } => {
                (F::STATIC_TEXT_FAILURE_CONTROL_CHARACTER, label, None, None)
            }
            E::SurroundingWhitespace { label } => (
                F::STATIC_TEXT_FAILURE_SURROUNDING_WHITESPACE,
                label,
                None,
                None,
            ),
            E::TooLong {
                label,
                max_bytes,
                actual_bytes,
            } => (
                F::STATIC_TEXT_FAILURE_TOO_LONG,
                label,
                Some(*max_bytes as u64),
                Some(*actual_bytes as u64),
            ),
        };
        wire::StaticMsvcNameValue {
            address: address.get(),
            failure: failure.into(),
            label: label.to_string(),
            maximum_bytes,
            actual_bytes,
            ..Default::default()
        }
    }
}
