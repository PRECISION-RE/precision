use std::io;

use super::pending_operation::PendingOperation;
use super::survival_policy::SurvivalPolicy;

/// State of the simulated disk: what the program sees, what a sync flushed and what is still pending.
#[derive(Debug, Default)]
pub(super) struct DiskState {
    /// The image as of the last sync.
    durable: Vec<u8>,
    /// The image the program reads: the durable image with every pending change applied.
    volatile: Vec<u8>,
    /// Changes made since the last sync, in order.
    pending: Vec<PendingOperation>,
    /// Operations performed so far: writes, resizes and syncs.
    operations: u64,
    /// Operation count at which the power fails, when armed.
    cut_at: Option<u64>,
    /// Whether the power has failed.
    lost_power: bool,
}

impl DiskState {
    /// A disk whose image, durable and visible, is `image`.
    pub(super) fn with_image(image: Vec<u8>) -> Self {
        Self {
            durable: image.clone(),
            volatile: image,
            ..Self::default()
        }
    }

    pub(super) const fn operations(&self) -> u64 {
        self.operations
    }

    pub(super) const fn lost_power(&self) -> bool {
        self.lost_power
    }

    /// Arms the power failure: the operation numbered `operations` and every later one fail.
    pub(super) const fn arm(&mut self, operations: u64) {
        self.cut_at = Some(operations);
    }

    /// Starts an operation, or fails it when the power is out or fails now.
    fn begin(&mut self) -> io::Result<()> {
        if self.lost_power {
            return Err(Self::power_error());
        }
        if self.cut_at.is_some_and(|cut| self.operations >= cut) {
            self.lost_power = true;
            return Err(Self::power_error());
        }
        self.operations += 1;
        Ok(())
    }

    fn power_error() -> io::Error {
        io::Error::other("simulated power cut")
    }

    pub(super) fn length(&self) -> io::Result<u64> {
        if self.lost_power {
            return Err(Self::power_error());
        }
        Ok(self.volatile.len() as u64)
    }

    pub(super) fn read(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        if self.lost_power {
            return Err(Self::power_error());
        }
        let start = usize::try_from(offset)
            .map_err(|_| io::Error::new(io::ErrorKind::UnexpectedEof, "offset out of range"))?;
        let end = start
            .checked_add(out.len())
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "range out of bounds"))?;
        let source = self
            .volatile
            .get(start..end)
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "read past the end"))?;
        out.copy_from_slice(source);
        Ok(())
    }

    pub(super) fn set_length(&mut self, length: u64) -> io::Result<()> {
        self.begin()?;
        let operation = PendingOperation::SetLength { length };
        operation.apply(&mut self.volatile);
        self.pending.push(operation);
        Ok(())
    }

    pub(super) fn write(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        self.begin()?;
        let operation = PendingOperation::Write {
            offset,
            data: data.to_vec(),
        };
        operation.apply(&mut self.volatile);
        self.pending.push(operation);
        Ok(())
    }

    pub(super) fn sync(&mut self) -> io::Result<()> {
        self.begin()?;
        self.durable.clone_from(&self.volatile);
        self.pending.clear();
        Ok(())
    }

    /// The image a disk holds after a power cut that keeps the pending writes `policy` names.
    pub(super) fn surviving_image(&self, policy: SurvivalPolicy) -> Vec<u8> {
        let mut image = self.durable.clone();
        match policy {
            SurvivalPolicy::SyncedOnly => {}
            SurvivalPolicy::Everything => image.clone_from(&self.volatile),
            SurvivalPolicy::FirstUnsynced(count) => {
                for operation in self.pending.iter().take(count) {
                    operation.apply(&mut image);
                }
            }
            SurvivalPolicy::AlternatingUnsynced => {
                for operation in self.pending.iter().step_by(2) {
                    operation.apply(&mut image);
                }
            }
        }
        image
    }
}

#[cfg(test)]
mod tests {
    use super::{DiskState, SurvivalPolicy};

    fn disk_with_unsynced_writes() -> DiskState {
        let mut disk = DiskState::default();
        disk.set_length(8).unwrap();
        disk.write(0, &[1, 1]).unwrap();
        disk.sync().unwrap();
        disk.write(2, &[2, 2]).unwrap();
        disk.write(4, &[3, 3]).unwrap();
        disk.write(6, &[4, 4]).unwrap();
        disk
    }

    #[test]
    fn what_the_program_reads_includes_the_unsynced_writes() {
        let disk = disk_with_unsynced_writes();
        let mut out = [0; 8];
        disk.read(0, &mut out).unwrap();
        assert_eq!(out, [1, 1, 2, 2, 3, 3, 4, 4]);
    }

    #[test]
    fn a_power_cut_keeps_what_the_policy_names() {
        let disk = disk_with_unsynced_writes();
        assert_eq!(
            disk.surviving_image(SurvivalPolicy::SyncedOnly),
            [1, 1, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            disk.surviving_image(SurvivalPolicy::Everything),
            [1, 1, 2, 2, 3, 3, 4, 4]
        );
        assert_eq!(
            disk.surviving_image(SurvivalPolicy::FirstUnsynced(2)),
            [1, 1, 2, 2, 3, 3, 0, 0]
        );
        assert_eq!(
            disk.surviving_image(SurvivalPolicy::AlternatingUnsynced),
            [1, 1, 2, 2, 0, 0, 4, 4]
        );
    }

    #[test]
    fn a_sync_makes_the_pending_writes_durable() {
        let mut disk = disk_with_unsynced_writes();
        disk.sync().unwrap();
        assert_eq!(
            disk.surviving_image(SurvivalPolicy::SyncedOnly),
            [1, 1, 2, 2, 3, 3, 4, 4]
        );
    }

    #[test]
    fn the_armed_operation_and_every_later_one_fail() {
        let mut disk = DiskState::default();
        disk.arm(2);
        disk.set_length(4).unwrap();
        disk.write(0, &[1]).unwrap();
        assert!(disk.write(1, &[2]).is_err());
        assert!(disk.lost_power());
        assert!(disk.sync().is_err());
        let mut out = [0; 1];
        assert!(disk.read(0, &mut out).is_err());
        assert_eq!(disk.operations(), 2);
        assert_eq!(
            disk.surviving_image(SurvivalPolicy::Everything),
            [1, 0, 0, 0]
        );
    }

    #[test]
    fn a_read_past_the_end_fails() {
        let disk = DiskState::with_image(vec![1, 2, 3]);
        let mut out = [0; 4];
        assert!(disk.read(0, &mut out).is_err());
    }
}
