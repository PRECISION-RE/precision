//! What a session has said of a recorded entry that it cannot write, so that each change of it is said once.

use precision_project::Sequence;

/// The last refusal that was said, with the entry it names.
#[derive(Debug, Default)]
pub(super) struct PendingNotice {
    told: Option<(Sequence, String)>,
}

impl PendingNotice {
    /// Whether the refusal to write `entry`, as `account` describes it, is still to be said.
    pub(super) fn refused(&mut self, entry: Sequence, account: &str) -> bool {
        let new = self.told.as_ref().is_none_or(|(_, told)| told != account);
        if new {
            self.told = Some((entry, account.to_owned()));
        }
        new
    }

    /// Whether the entry that was said to wait is one of those the journal marks as written, through `written`.
    /// It is said once.
    pub(super) fn written_through(&mut self, written: Sequence) -> bool {
        self.told.take_if(|(entry, _)| *entry <= written).is_some()
    }
}

#[cfg(test)]
mod tests {
    use precision_project::Sequence;

    use super::PendingNotice;

    const FIRST: Sequence = Sequence::new(3);
    const BEFORE_FIRST: Sequence = Sequence::new(2);

    #[test]
    fn an_entry_is_said_written_only_once_the_journal_marks_it() {
        let mut notice = PendingNotice::default();
        assert!(!notice.written_through(FIRST));

        assert!(notice.refused(FIRST, "held"));
        assert!(!notice.refused(FIRST, "held"));
        assert!(!notice.written_through(BEFORE_FIRST));
        assert!(notice.refused(FIRST, "changed"));
        assert!(!notice.written_through(BEFORE_FIRST));

        assert!(notice.written_through(FIRST));
        assert!(!notice.written_through(FIRST));
    }
}
