use std::process::ExitStatus;

/// Checked native termination of the daemon before it admits a client.
#[derive(Debug, bon::Builder)]
pub(crate) struct DaemonAbort {
    /// Actual child process identifier.
    pub(crate) process: u32,
    /// Native self-termination status.
    pub(crate) status: ExitStatus,
    /// Captured first stdout line, empty before binding.
    pub(crate) startup_line: String,
    /// Complete native stderr retained after termination.
    pub(crate) stderr: String,
}

impl DaemonAbort {
    /// Checks the platform abort status and absence of readiness, retaining native diagnostics.
    pub(crate) fn assert_expected(&self) {
        #[cfg(windows)]
        assert_eq!(
            self.status.code(),
            Some(crate::constants::WINDOWS_ABORT_EXIT_STATUS),
            "{self:?}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(
                self.status.signal(),
                Some(crate::constants::UNIX_ABORT_SIGNAL),
                "{self:?}"
            );
        }
        assert!(self.startup_line.is_empty(), "{self:?}");
        eprintln!(
            "expected daemon abort: process={}, status={}, stderr={}",
            self.process, self.status, self.stderr
        );
    }
}
