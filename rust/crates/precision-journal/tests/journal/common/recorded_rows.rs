use std::ops::Deref;

use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_store::{BackendError, StoreError, TableName};

/// Retained test observations admitted before identity or key copies.
#[derive(Debug, Default)]
pub(crate) struct RecordedRows {
    rows: Vec<(String, Vec<u8>)>,
    bounds: ResourceBounds,
}

impl RecordedRows {
    /// Configured retention admission for test instrumentation.
    pub(crate) fn with_bounds(bounds: ResourceBounds) -> Self {
        Self {
            rows: Vec::new(),
            bounds,
        }
    }

    pub(crate) fn record(&mut self, table: TableName<'_>, key: &[u8]) -> Result<(), StoreError> {
        let mut retained = self
            .bounds
            .checked_total(
                ResourceBound::PassMemory,
                size_of::<Self>() as u64,
                (self.rows.capacity() * size_of::<(String, Vec<u8>)>()) as u64,
            )
            .map_err(backend)?;
        for (name, key) in &self.rows {
            retained = self
                .bounds
                .checked_total(ResourceBound::PassMemory, retained, name.capacity() as u64)
                .map_err(backend)?;
            retained = self
                .bounds
                .checked_total(ResourceBound::PassMemory, retained, key.capacity() as u64)
                .map_err(backend)?;
        }
        let name_admitted = self
            .bounds
            .checked_total(
                ResourceBound::PassMemory,
                retained,
                table.as_str().len() as u64,
            )
            .map_err(backend)?;
        let payload_admitted = self
            .bounds
            .checked_total(ResourceBound::PassMemory, name_admitted, key.len() as u64)
            .map_err(backend)?;
        if self.rows.len() == self.rows.capacity() {
            self.bounds
                .checked_total(
                    ResourceBound::PassMemory,
                    payload_admitted,
                    size_of::<(String, Vec<u8>)>() as u64,
                )
                .map_err(backend)?;
        }
        let mut name = String::new();
        let mut copied_key = Vec::new();
        name.try_reserve_exact(table.as_str().len())
            .map_err(backend)?;
        copied_key.try_reserve_exact(key.len()).map_err(backend)?;
        self.rows.try_reserve_exact(1).map_err(backend)?;
        name.push_str(table.as_str());
        copied_key.extend_from_slice(key);
        self.rows.push((name, copied_key));
        Ok(())
    }

    pub(crate) fn clear(&mut self) {
        self.rows.clear();
    }
}

impl Deref for RecordedRows {
    type Target = [(String, Vec<u8>)];

    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

fn backend(source: impl std::error::Error + Send + Sync + 'static) -> StoreError {
    StoreError::Backend(BackendError::new(source))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use precision_resource_bounds::ResourceBoundError;
    /// Name-charge refusal before key ownership or container growth.
    pub(crate) fn assert_name_charge_boundary(
        mut exercise: impl FnMut(ResourceBounds, &str, &[u8]) -> (Result<(), StoreError>, RecordedRows),
    ) {
        let short = String::from("short");
        let key = b"k";
        let remaining = size_of::<(String, Vec<u8>)>() + short.len() + key.len();
        let limit = (size_of::<RecordedRows>() + remaining) as u64;
        let bounds = || ResourceBounds::builder().pass_memory_bytes(limit).build();
        let (admitted, rows) = exercise(bounds(), &short, key);
        admitted.unwrap();
        assert_eq!(&*rows, &[(short, key.to_vec())]);
        assert!(rows.rows.capacity() > 0);

        let long = "n".repeat(remaining + 1);
        let (refused, rows) = exercise(bounds(), &long, key);
        let StoreError::Backend(source) = refused.unwrap_err() else {
            panic!("name refusal must preserve the resource cause");
        };
        let cause = std::error::Error::source(&source)
            .unwrap()
            .downcast_ref::<ResourceBoundError>()
            .unwrap();
        assert!(matches!(
            cause,
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: observed_limit,
                attempted,
            } if *observed_limit == limit && *attempted == limit + 1
        ));
        assert!(rows.is_empty());
        assert_eq!(rows.rows.capacity(), 0);
    }

    #[test]
    fn name_charge_refuses_before_any_owned_copy_or_capacity_growth() {
        assert_name_charge_boundary(|bounds, name, key| {
            let mut rows = RecordedRows::with_bounds(bounds);
            let result = rows.record(TableName::new(name).unwrap(), key);
            (result, rows)
        });
    }

    #[test]
    fn refused_name_is_never_copied_or_recorded() {
        let mut rows = RecordedRows {
            rows: Vec::new(),
            bounds: ResourceBounds::builder().pass_memory_bytes(0).build(),
        };
        let error = rows
            .record(TableName::new("unadmitted-name").unwrap(), b"key")
            .unwrap_err();
        let StoreError::Backend(source) = error else {
            panic!("typed resource source required")
        };
        assert!(
            std::error::Error::source(&source)
                .unwrap()
                .is::<ResourceBoundError>()
        );
        assert_eq!(rows.len(), 0);
        assert_eq!(rows.rows.capacity(), 0);
    }

    #[test]
    fn retained_dynamic_identity_outlives_its_source() {
        let mut rows = RecordedRows::default();
        {
            let name = String::from("dynamic-family");
            rows.record(TableName::new(&name).unwrap(), b"key").unwrap();
        }
        assert_eq!(rows[0], (String::from("dynamic-family"), b"key".to_vec()));
        rows.clear();
        assert_eq!(rows.len(), 0);
    }
}
