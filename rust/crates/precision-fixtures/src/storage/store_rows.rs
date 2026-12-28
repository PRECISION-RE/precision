use std::collections::BTreeMap;

use precision_store::{KeyValue, Store, StoreRead, TableName};

/// Original keys, values and empty table names from one coherent store read.
pub fn all_table_rows(store: &impl Store) -> BTreeMap<String, Vec<KeyValue>> {
    read_table_rows(&store.read().unwrap())
}

/// Original keys, values and empty table names from the supplied snapshot.
pub fn read_table_rows(reader: &impl StoreRead) -> BTreeMap<String, Vec<KeyValue>> {
    use std::ops::{Bound, ControlFlow};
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
