/// Which of the writes made since the last sync a power cut leaves on the disk.
///
/// A disk may persist any part of what was not synced, in any order; the policies cover the cases that matter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SurvivalPolicy {
    /// Only what a sync had flushed: every later write is lost.
    SyncedOnly,
    /// Every write made before the cut, as if the cache had been flushed at the last moment.
    Everything,
    /// The first writes after the last sync, in order, up to the given count.
    FirstUnsynced(usize),
    /// Every other write after the last sync, starting with the first: a torn state with holes.
    AlternatingUnsynced,
}
