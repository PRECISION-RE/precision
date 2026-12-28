use crate::constants::{
    MAX_SID_PARTS, MIN_SID_PARTS, SDDL_OWNER_COMPONENT, SID_PREFIX, WINDOWS_CLIENT_ACCESS_MASK,
};
use crate::error::SecurityIdentifierError;

/// User-owned pipe descriptor with a protected discretionary access list.
///
/// Clients receive read, write and synchronization rights.
/// Owners may read the descriptor; deletion and descriptor changes are excluded.
/// Medium integrity admits unelevated clients to an elevated daemon and refuses low-integrity processes.
///
/// interprocess pipe admission requires an omitted primary-group component.
#[derive(Debug, Clone, Copy)]
pub(super) struct UserOnlyDescriptor;

impl UserOnlyDescriptor {
    /// The descriptor string for the user `sid`.
    ///
    /// # Errors
    ///
    /// [`SecurityIdentifierError`] when `sid` is not exactly one security identifier.
    pub(super) fn sddl(sid: &str) -> Result<String, SecurityIdentifierError> {
        Self::validate_account(sid)?;
        Ok(format!(
            "{SDDL_OWNER_COMPONENT}{sid}D:P(A;;{WINDOWS_CLIENT_ACCESS_MASK};;;{sid})(A;;RC;;;OW)S:(ML;;NW;;;ME)"
        ))
    }

    /// Checks that `text` is exactly one security identifier of the first revision.
    ///
    /// # Errors
    ///
    /// [`SecurityIdentifierError`] when it is not.
    pub(super) fn validate_account(text: &str) -> Result<(), SecurityIdentifierError> {
        let numbers = text.strip_prefix(SID_PREFIX).ok_or_else(|| {
            SecurityIdentifierError::MissingPrefix {
                text: text.to_owned(),
                prefix: SID_PREFIX,
            }
        })?;
        let parts = numbers.split('-').count() + 1;
        let all_numbers = numbers
            .split('-')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
        if !all_numbers || !(MIN_SID_PARTS..=MAX_SID_PARTS).contains(&parts) {
            return Err(SecurityIdentifierError::NotOneIdentifier {
                text: text.to_owned(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::UserOnlyDescriptor;

    const SID: &str = "S-1-5-21-2343902875-957699614-650375335-1001";

    #[test]
    fn the_descriptor_is_the_hardened_one_the_decision_records() {
        let sddl = UserOnlyDescriptor::sddl(SID).unwrap();

        assert_eq!(
            sddl,
            format!("O:{SID}D:P(A;;0x0012019F;;;{SID})(A;;RC;;;OW)S:(ML;;NW;;;ME)")
        );
    }

    #[test]
    fn the_descriptor_never_carries_a_primary_group_component() {
        let sddl = UserOnlyDescriptor::sddl(SID).unwrap();

        assert!(!sddl.contains("G:"), "{sddl}");
    }

    #[test]
    fn something_other_than_one_security_identifier_builds_no_descriptor() {
        for text in [
            "",
            "S-1-5",
            "S-1-5-21)(A;;GA;;;WD",
            "S-1-5-21-",
            "S-1-5--21",
            "S-1-5-21-1-2-3-4-5-6-7-8-9-10-11-12-13-14-15-16-17",
            "WD",
            "S-1-5-21-1 S-1-5-21-2",
        ] {
            assert!(UserOnlyDescriptor::sddl(text).is_err(), "{text:?}");
        }
    }
}
