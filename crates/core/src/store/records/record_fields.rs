//! How records write a duration: `"seconds":112.4`. A time,
//! `"finished":"2026-12-01T14:02:11Z"`, is `Timestamp`'s own form.

use std::time::Duration;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serializer};

/// `duration` to the nearest millisecond, as a record keeps it.
pub(crate) fn to_milliseconds(duration: Duration) -> Duration {
    let milliseconds = duration.as_nanos().saturating_add(500_000) / 1_000_000;
    Duration::from_millis(u64::try_from(milliseconds).unwrap_or(u64::MAX))
}

/// Writes a duration as seconds, to the millisecond.
pub(crate) fn serialize_seconds<S: Serializer>(
    duration: &Duration,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_f64(to_milliseconds(*duration).as_secs_f64())
}

/// Reads seconds as a duration.
pub(crate) fn deserialize_seconds<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Duration, D::Error> {
    let seconds = f64::deserialize(deserializer)?;
    let duration = Duration::try_from_secs_f64(seconds).map_err(D::Error::custom)?;
    Ok(to_milliseconds(duration))
}
