use serde::{Deserialize, Serialize};

/// Commit instant and its recorded local offset from UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, bon::Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitTime {
    #[serde(with = "precision_decimal_integer::decimal_string")]
    seconds_since_unix_epoch: i64,
    offset_seconds: i32,
}

impl CommitTime {
    /// Signed whole seconds from the Unix epoch.
    #[must_use]
    pub const fn seconds_since_unix_epoch(self) -> i64 {
        self.seconds_since_unix_epoch
    }

    /// Original local offset from UTC in seconds.
    #[must_use]
    pub const fn offset_seconds(self) -> i32 {
        self.offset_seconds
    }
}

#[cfg(test)]
mod tests {
    use super::CommitTime;

    #[test]
    fn complete_signed_seconds_and_offsets_round_trip_without_precision_loss() {
        for (seconds, offset) in [(i64::MIN, -3600), (-1, 19800), (0, 0), (i64::MAX, 3600)] {
            let time = CommitTime::builder()
                .seconds_since_unix_epoch(seconds)
                .offset_seconds(offset)
                .build();
            assert_eq!(time.seconds_since_unix_epoch(), seconds);
            assert_eq!(time.offset_seconds(), offset);
            let encoded = serde_json::to_value(time).unwrap();
            assert_eq!(encoded["seconds_since_unix_epoch"], seconds.to_string());
            assert_eq!(encoded["offset_seconds"], offset);
            assert_eq!(serde_json::from_value::<CommitTime>(encoded).unwrap(), time);
        }
    }

    #[test]
    fn time_decoding_refuses_noncanonical_seconds_and_unknown_fields() {
        for encoded in [
            r#"{"seconds_since_unix_epoch":1,"offset_seconds":0}"#,
            r#"{"seconds_since_unix_epoch":"01","offset_seconds":0}"#,
            r#"{"seconds_since_unix_epoch":"-0","offset_seconds":0}"#,
            r#"{"seconds_since_unix_epoch":"9223372036854775808","offset_seconds":0}"#,
            r#"{"seconds_since_unix_epoch":"0","offset_seconds":2147483648}"#,
            r#"{"seconds_since_unix_epoch":"0","offset_seconds":0,"extra":true}"#,
        ] {
            assert!(
                serde_json::from_str::<CommitTime>(encoded).is_err(),
                "{encoded}"
            );
        }
    }
}
