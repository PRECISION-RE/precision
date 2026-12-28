//! The names of the cut points of a transaction and of a checkpoint, as the command line spells them.

use precision_cut_points::CutPoint;

use crate::constants::{CHECKPOINT_FLUSHED_BEFORE_RECORD, CHECKPOINT_INTENT_RECORDED};

/// Every cut point, in the order a transaction and a checkpoint reach them.
///
/// The journal, the git connector and the project each own some of them; the names are the strings the owners
/// declare, and the tests of this crate check that they agree.
pub const CUT_POINT_NAMES: [&str; 6] = [
    "journal-committed-before-materialization",
    "materialization-partial",
    "checkpoint-intent-recorded",
    "checkpoint-objects-written",
    "checkpoint-ref-moved-before-flush",
    "checkpoint-flushed-before-record",
];

/// The cut point called `name`, `None` for a name that is not one of [`CUT_POINT_NAMES`].
#[must_use]
pub fn named_cut_point(name: &str) -> Option<CutPoint> {
    let known = [
        precision_journal::constants::JOURNAL_COMMITTED_BEFORE_MATERIALIZATION,
        precision_journal::constants::MATERIALIZATION_PARTIAL,
        CHECKPOINT_INTENT_RECORDED,
        CutPoint::new("checkpoint-objects-written"),
        CutPoint::new("checkpoint-ref-moved-before-flush"),
        CHECKPOINT_FLUSHED_BEFORE_RECORD,
    ];
    known.into_iter().find(|point| point.name() == name)
}

#[cfg(test)]
mod tests {
    use precision_version_control_gix::constants::{
        CHECKPOINT_OBJECTS_WRITTEN, CHECKPOINT_REF_MOVED_BEFORE_FLUSH,
    };

    use super::{CUT_POINT_NAMES, named_cut_point};

    #[test]
    fn every_listed_name_is_a_cut_point_of_the_same_name() {
        for name in CUT_POINT_NAMES {
            assert_eq!(named_cut_point(name).map(|point| point.name()), Some(name));
        }
    }

    #[test]
    fn an_unknown_name_is_no_cut_point() {
        assert_eq!(named_cut_point("nowhere"), None);
    }

    #[test]
    fn the_names_agree_with_the_points_the_git_connector_declares() {
        assert_eq!(CHECKPOINT_OBJECTS_WRITTEN.name(), CUT_POINT_NAMES[3]);
        assert_eq!(CHECKPOINT_REF_MOVED_BEFORE_FLUSH.name(), CUT_POINT_NAMES[4]);
    }
}
