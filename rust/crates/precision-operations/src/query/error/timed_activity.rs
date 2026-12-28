use std::fmt;

/// What a query was doing when its time budget ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimedActivity {
    /// Finding its report and searching it.
    Search,
    /// Waiting for another query to read the stored report they both need.
    ReadWait,
}

impl fmt::Display for TimedActivity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Search => "the search",
            Self::ReadWait => "the wait for another query to read the stored report",
        })
    }
}
