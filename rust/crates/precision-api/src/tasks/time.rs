use std::time::{SystemTime, UNIX_EPOCH};

use jiff::Timestamp;

use super::error::TaskTimeError;
use crate::constants::RFC3339_MILLISECOND_FORMAT;

/// The instant as RFC 3339 UTC text with millisecond precision.
///
/// # Errors
///
/// [`TaskTimeError::BeforeEpoch`] for an instant before the Unix epoch.
/// [`TaskTimeError::OutOfRange`] for an instant outside the calendar range.
pub(crate) fn rfc3339(instant: SystemTime) -> Result<String, TaskTimeError> {
    instant.duration_since(UNIX_EPOCH)?;
    let timestamp = Timestamp::try_from(instant)?;
    Ok(timestamp.strftime(RFC3339_MILLISECOND_FORMAT).to_string())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::{TaskTimeError, rfc3339};

    #[test]
    fn the_epoch_is_the_first_instant_of_1970() {
        assert_eq!(rfc3339(UNIX_EPOCH).unwrap(), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn known_instants_are_written_as_the_calendar_says() {
        // 2000-02-29 12:34:56.789 UTC, a leap day, and 2026-10-08 00:00:00 UTC.
        assert_eq!(
            rfc3339(UNIX_EPOCH + Duration::new(951_827_696, 789_000_000)).unwrap(),
            "2000-02-29T12:34:56.789Z"
        );
        assert_eq!(
            rfc3339(UNIX_EPOCH + Duration::from_hours(497_616)).unwrap(),
            "2026-10-08T00:00:00.000Z"
        );
    }

    #[test]
    fn the_last_second_of_a_year_rolls_over_to_the_next() {
        assert_eq!(
            rfc3339(UNIX_EPOCH + Duration::from_secs(946_684_799)).unwrap(),
            "1999-12-31T23:59:59.000Z"
        );
        assert_eq!(
            rfc3339(UNIX_EPOCH + Duration::from_hours(262_968)).unwrap(),
            "2000-01-01T00:00:00.000Z"
        );
    }

    #[test]
    fn an_instant_before_the_epoch_is_an_error_and_not_the_epoch() {
        let refused = rfc3339(UNIX_EPOCH - Duration::from_secs(1));

        assert!(matches!(refused, Err(TaskTimeError::BeforeEpoch(_))));
    }

    #[test]
    fn an_instant_beyond_the_calendar_is_an_error() {
        // A hundred million hours is about eleven thousand years, past the last year the library represents.
        let refused = rfc3339(UNIX_EPOCH + Duration::from_hours(100_000_000));

        assert!(matches!(refused, Err(TaskTimeError::OutOfRange(_))));
    }
}
