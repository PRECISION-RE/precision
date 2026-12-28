/// One original-account memory observation or ownership change.
#[derive(Clone, Copy)]
pub(super) enum MemoryChange {
    Check { additional: u64 },
    Retain { additional: u64 },
    LiveAdd { additional: u64, owned: u64 },
    LiveRelease { bytes: u64 },
    Adopt { bytes: u64 },
}
