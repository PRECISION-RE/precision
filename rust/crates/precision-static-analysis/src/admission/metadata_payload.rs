use precision_bounded_text::TextValueError;
use precision_msvc::MsvcMetadataError;
use std::borrow::Cow;

pub(crate) fn metadata_error_payload(error: &MsvcMetadataError) -> usize {
    match error {
        MsvcMetadataError::NameEncoding { source, .. } => source.as_bytes().len(),
        MsvcMetadataError::NameValue { source, .. } => match source {
            TextValueError::Empty { label }
            | TextValueError::TooLong { label, .. }
            | TextValueError::ControlCharacter { label }
            | TextValueError::SurroundingWhitespace { label } => match label {
                Cow::Borrowed(_) => 0,
                Cow::Owned(text) => text.len(),
            },
        },
        MsvcMetadataError::Unmapped { .. }
        | MsvcMetadataError::LocatorSignature { .. }
        | MsvcMetadataError::HierarchySignature { .. }
        | MsvcMetadataError::EmptyHierarchy
        | MsvcMetadataError::HierarchyRange { .. }
        | MsvcMetadataError::RootMismatch { .. }
        | MsvcMetadataError::TypeDecoration { .. }
        | MsvcMetadataError::UnterminatedName { .. }
        | MsvcMetadataError::MissingBaseHierarchy { .. }
        | MsvcMetadataError::DeclaredStructureSize { .. }
        | MsvcMetadataError::Exception(_) => 0,
    }
}
