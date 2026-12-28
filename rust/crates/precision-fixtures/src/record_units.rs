use serde::Serialize;

/// Largest `encode_identity` length among `units`, zero when there are none.
///
/// The journal owns the record-unit rule; this measures the units that the tests bound.
pub fn largest_identity_encoding<T: Serialize>(units: impl IntoIterator<Item = T>) -> usize {
    units
        .into_iter()
        .map(|unit| {
            precision_project_format::encode_identity(&unit)
                .unwrap()
                .len()
        })
        .max()
        .unwrap_or(0)
}
