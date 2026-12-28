use super::StoreSchemaVersion;

/// First shipped table representation supported by forward admission.
pub(super) const FIRST_SHIPPED_SCHEMA: StoreSchemaVersion = StoreSchemaVersion::new(0, 0, 1);
