use std::collections::BTreeMap;
use std::ops::{Bound, ControlFlow};

use precision_store::{KeyValue, StoreRead, TableName};

/// Exact table names, keys and original values from one coherent read transaction.
pub(in crate::derived::storage) fn snapshot(
    reader: &impl StoreRead,
) -> BTreeMap<String, Vec<KeyValue>> {
    let mut names = Vec::new();
    reader
        .visit_table_metadata(&mut |raw| {
            names.push(raw.validate().unwrap().name.as_str().to_owned());
            ControlFlow::Continue(())
        })
        .unwrap();
    names
        .into_iter()
        .map(|name| {
            let mut rows = Vec::new();
            reader
                .visit_range(
                    TableName::new(&name).unwrap(),
                    Bound::Unbounded,
                    Bound::Unbounded,
                    &mut |key, value| {
                        rows.push(KeyValue::new(key.to_vec(), value.to_vec()));
                        ControlFlow::Continue(())
                    },
                )
                .unwrap();
            (name, rows)
        })
        .collect()
}
