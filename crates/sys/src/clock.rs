//! Points in time, as urepo's own types so that a simulated clock can make them.

use std::fmt::{self, Display};
use std::str::FromStr;
use std::time::Duration;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// A reading of the monotonic clock, as the time since the [`Sys`](crate::Sys) started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(Duration);

impl Instant {
    /// The reading at `elapsed` after the clock started.
    #[must_use]
    pub const fn from_elapsed(elapsed: Duration) -> Self {
        Self(elapsed)
    }

    /// The time from `earlier` to this reading, or zero when `earlier` is later.
    #[must_use]
    pub fn duration_since(self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}

/// A reading of the wall clock, as the time since the Unix epoch in UTC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(Duration);

impl Timestamp {
    /// The reading at `since_epoch` after the Unix epoch.
    #[must_use]
    pub const fn from_unix(since_epoch: Duration) -> Self {
        Self(since_epoch)
    }

    /// The time since the Unix epoch.
    #[must_use]
    pub const fn since_epoch(self) -> Duration {
        self.0
    }

    /// Whole seconds since the Unix epoch.
    #[must_use]
    pub const fn unix_seconds(self) -> u64 {
        self.0.as_secs()
    }
}

/// Writes the reading as RFC 3339 in UTC with whole seconds, such as
/// `2026-12-01T14:02:11Z`.
impl Display for Timestamp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seconds = self.0.as_secs();
        let (year, month, day) = civil_from_days(seconds / 86_400);
        let second_of_day = seconds % 86_400;
        write!(
            formatter,
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
            second_of_day / 3600,
            second_of_day % 3600 / 60,
            second_of_day % 60
        )
    }
}

/// Reads RFC 3339: what [`Display`] writes, and also a fraction of a second,
/// which is dropped, and an offset such as `+02:00` in place of `Z`, as
/// GitHub and S3 write times.
impl FromStr for Timestamp {
    type Err = TimestampError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        parse(text).ok_or_else(|| TimestampError {
            text: text.to_owned(),
        })
    }
}

/// Writes the reading as [`Display`] does, as a string.
impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// Reads a string as [`FromStr`] does.
impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(D::Error::custom)
    }
}

/// Text that is not a time [`Timestamp`] reads.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("`{text}` is not a time such as 2026-12-01T14:02:11Z")]
pub struct TimestampError {
    /// The text that was read.
    pub text: String,
}

/// `YYYY-MM-DDTHH:MM:SS`, an optional fraction, then `Z` or `±HH:MM`, on or
/// after the Unix epoch.
fn parse(text: &str) -> Option<Timestamp> {
    let bytes = text.as_bytes();
    let separators = [(4, b'-'), (7, b'-'), (13, b':'), (16, b':')];
    if bytes.len() < 20
        || separators.iter().any(|&(index, byte)| bytes[index] != byte)
        || !matches!(bytes[10], b'T' | b't')
    {
        return None;
    }
    let number = |range: std::ops::Range<usize>| -> Option<u64> {
        let digits = text.get(range)?;
        digits
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| digits.parse().ok())?
    };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if year < 1970
        || !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut rest = &text[19..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = &fraction[digits..];
    }
    let offset: i64 = match rest.as_bytes() {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let end = text.len();
            let (hours, minutes) = (number(end - 5..end - 3)?, number(end - 2..end)?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            let seconds = i64::try_from(hours * 3600 + minutes * 60).ok()?;
            if *sign == b'+' { seconds } else { -seconds }
        }
        _ => return None,
    };
    let local = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
    let utc = i64::try_from(local).ok()?.checked_sub(offset)?;
    Some(Timestamp::from_unix(Duration::from_secs(
        u64::try_from(utc).ok()?,
    )))
}

/// The number of days in `month` of `year` in the proleptic Gregorian calendar.
const fn days_in_month(year: u64, month: u64) -> u64 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap =
                year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
            if leap { 29 } else { 28 }
        }
        _ => 31,
    }
}

/// The days since the Unix epoch of a date in the proleptic Gregorian
/// calendar, on or after the epoch (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: u64, month: u64, day: u64) -> u64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year / 400;
    let year_of_era = year % 400;
    let month_index = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The year, month, and day of a count of days since the Unix epoch, in the
/// proleptic Gregorian calendar.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    // Howard Hinnant's `civil_from_days`, for days on or after the epoch.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timestamp_prints_as_rfc_3339() {
        let record = Timestamp::from_unix(Duration::from_secs(1_796_133_731));
        assert_eq!(record.to_string(), "2026-12-01T14:02:11Z");
        assert_eq!(Timestamp::default().to_string(), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn a_time_reads_back_what_a_timestamp_prints() {
        for seconds in [0, 951_782_400, 1_796_133_731, 4_102_444_799] {
            let time = Timestamp::from_unix(Duration::from_secs(seconds));
            assert_eq!(time.to_string().parse(), Ok(time), "{time}");
        }
    }

    #[test]
    fn a_fraction_is_dropped_and_an_offset_is_applied() {
        let time = Timestamp::from_unix(Duration::from_secs(1_796_133_731));
        for text in [
            "2026-12-01T14:02:11.000Z",
            "2026-12-01T14:02:11.987654321Z",
            "2026-12-01T16:02:11+02:00",
            "2026-12-01T09:32:11.5-04:30",
            "2026-12-01t14:02:11z",
        ] {
            assert_eq!(text.parse(), Ok(time), "{text}");
        }
    }

    #[test]
    fn a_time_in_another_form_is_refused() {
        for text in [
            "2026-12-01 14:02:11Z",
            "2026-12-01T14:02:11",
            "2026-13-01T14:02:11Z",
            "2026-02-29T00:00:00Z",
            "2026-02-31T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "2100-02-29T00:00:00Z",
            "1969-12-31T23:59:59Z",
            "1970-01-01T00:00:00+00:01",
            "2026-12-01T14:02:11.Z",
            "2026-12-01T14:02:11+0200",
            "2026-12-01T14:02:11+24:00",
            "2026-12-01T14:02:11Zjunk",
        ] {
            let parsed: Result<Timestamp, TimestampError> = text.parse();
            assert_eq!(
                parsed,
                Err(TimestampError {
                    text: text.to_owned()
                }),
                "{text}"
            );
        }
        for leap in ["2000-02-29T00:00:00Z", "2024-02-29T12:00:00Z"] {
            let parsed: Timestamp = leap.parse().expect("a leap day parses");
            assert_eq!(parsed.to_string(), leap);
        }
    }

    #[test]
    fn a_duration_never_goes_below_zero() {
        let early = Instant::from_elapsed(Duration::from_secs(1));
        let late = Instant::from_elapsed(Duration::from_secs(3));
        assert_eq!(late.duration_since(early), Duration::from_secs(2));
        assert_eq!(early.duration_since(late), Duration::ZERO);
    }
}
