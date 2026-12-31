use std::io::{self, Write};

use super::shown::shown;

/// Writes the events of the log to standard error, each event as one line of seen characters.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Diagnostics;

impl Write for Diagnostics {
    /// The subscriber hands over one whole event with each call.
    fn write(&mut self, event: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(event);
        let line = text.strip_suffix('\n').unwrap_or(&text);
        writeln!(io::stderr().lock(), "{}", shown(line))?;
        Ok(event.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stderr().flush()
    }
}
