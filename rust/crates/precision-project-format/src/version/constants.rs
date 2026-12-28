use super::FormatVersion;

/// Historical canonical representations qualified for forward admission.
pub(super) const SHIPPED_FORMATS: [FormatVersion; 4] = [
    FormatVersion::new(0, 0, 1),
    FormatVersion::new(0, 0, 2),
    FormatVersion::new(0, 0, 3),
    FormatVersion::new(0, 0, 4),
];
