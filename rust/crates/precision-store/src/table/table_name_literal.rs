/// Validates a literal table identity during compilation.
///
/// Dynamic names use [`crate::TableName::new`] and retain its typed failure.
///
/// ```compile_fail
/// const EMPTY: precision_store::TableName<'static> = precision_store::table_name!("");
/// ```
#[macro_export]
macro_rules! table_name {
    ($name:literal) => {
        const {
            match $crate::TableName::new($name) {
                Ok(identity) => identity,
                Err(_) => panic!("the table identity is empty"),
            }
        }
    };
}
