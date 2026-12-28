use super::StoreSchemaVersion;

/// The version an admitted control-bearing predecessor is re-stamped to, or `None` when it is not re-stamped.
///
/// Only the control predecessor re-stamps, and only to the family layout's version when that version differs from
/// the predecessor and is the one this build supports. The caller has already established that the store carries a
/// layout control. Every other case is refused by the caller with its typed refusal.
#[must_use]
pub(crate) fn restamp_target(
    found: &StoreSchemaVersion,
    family_layout: &StoreSchemaVersion,
    supported: &StoreSchemaVersion,
) -> Option<StoreSchemaVersion> {
    let restamps = found == &StoreSchemaVersion::control_predecessor()
        && family_layout != found
        && family_layout == supported;
    restamps.then(|| family_layout.clone())
}

#[cfg(test)]
mod tests {
    use super::{StoreSchemaVersion, restamp_target};

    fn version(patch: u64) -> StoreSchemaVersion {
        StoreSchemaVersion::new(0, 0, patch)
    }

    #[test]
    fn the_predecessor_is_re_stamped_when_the_family_layout_names_another_supported_version() {
        let predecessor = StoreSchemaVersion::control_predecessor();
        assert_eq!(
            restamp_target(&predecessor, &version(5), &version(5)),
            Some(version(5))
        );
    }

    #[test]
    fn the_re_stamp_is_inactive_while_the_family_layout_is_the_predecessor() {
        let predecessor = StoreSchemaVersion::control_predecessor();
        assert_eq!(
            restamp_target(&predecessor, &predecessor, &predecessor),
            None
        );
    }

    #[test]
    fn the_assigned_layout_advances_the_control_predecessor_once() {
        let predecessor = StoreSchemaVersion::control_predecessor();
        let layout = StoreSchemaVersion::family_layout();
        let supported = StoreSchemaVersion::current();
        assert_eq!(predecessor, version(4));
        assert!(layout > predecessor);
        assert_eq!(
            restamp_target(&predecessor, &layout, &supported),
            Some(supported.clone())
        );
        assert_eq!(restamp_target(&supported, &layout, &supported), None);
    }

    #[test]
    fn only_the_control_predecessor_is_ever_re_stamped() {
        assert_eq!(restamp_target(&version(3), &version(5), &version(5)), None);
        assert_eq!(restamp_target(&version(6), &version(5), &version(5)), None);
    }

    #[test]
    fn a_family_layout_the_build_does_not_support_is_not_stamped() {
        let predecessor = StoreSchemaVersion::control_predecessor();
        assert_eq!(
            restamp_target(&predecessor, &version(5), &version(6)),
            None,
            "a store is never stamped with a version this build would refuse to read"
        );
    }
}
