/// Cumulative retained usage and currently live scoped storage.
#[derive(Debug, Default)]
pub(super) struct UsageState {
    pub(super) retained: u64,
    pub(super) live: u64,
}
