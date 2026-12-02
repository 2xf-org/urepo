//! A length of time, such as the `soak` of an environment.

use std::fmt::{self, Display};
use std::str::FromStr;
use std::time::Duration;

use crate::model::names::name::NameError;
use crate::model::text::text_serde;

/// One time unit suffix and its length in seconds.
struct Unit {
    suffix: char,
    seconds: u64,
}

/// The units a period may be written in, largest first, with their seconds.
const UNITS: [Unit; 5] = [
    Unit {
        suffix: 'w',
        seconds: 7 * 86_400,
    },
    Unit {
        suffix: 'd',
        seconds: 86_400,
    },
    Unit {
        suffix: 'h',
        seconds: 3600,
    },
    Unit {
        suffix: 'm',
        seconds: 60,
    },
    Unit {
        suffix: 's',
        seconds: 1,
    },
];

/// A whole number of seconds, written as one or more whole numbers each
/// followed by a unit, largest unit first and each unit once: `w` weeks, `d`
/// days, `h` hours, `m` minutes, `s` seconds. `"2d"`, `"1h30m"` and `"90s"`
/// are periods; `"30m1h"` and `"1.5h"` are not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Period {
    seconds: u64,
}

impl Period {
    /// The period of `seconds` seconds.
    #[must_use]
    pub const fn from_seconds(seconds: u64) -> Self {
        Self { seconds }
    }

    /// The number of seconds.
    #[must_use]
    pub const fn seconds(self) -> u64 {
        self.seconds
    }

    /// The period as a [`Duration`].
    #[must_use]
    pub const fn as_duration(self) -> Duration {
        Duration::from_secs(self.seconds)
    }
}

impl FromStr for Period {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let refuse = |reason: &str| NameError::new(text, "period", reason);
        if text.is_empty() {
            return Err(refuse("it is a number and a unit, such as `24h`"));
        }
        let mut seconds: u64 = 0;
        let mut rest = text;
        let mut next_unit = 0;
        while !rest.is_empty() {
            let digits_end = rest
                .find(|character: char| !character.is_ascii_digit())
                .ok_or_else(|| refuse("each number is followed by w, d, h, m or s"))?;
            let (number, after) = rest.split_at(digits_end);
            let number: u64 = number
                .parse()
                .map_err(|_| refuse("each unit follows a whole number"))?;
            let suffix = after
                .chars()
                .next()
                .expect("a non-digit follows the digits");
            let position = UNITS[next_unit..]
                .iter()
                .position(|unit| unit.suffix == suffix)
                .ok_or_else(|| {
                    refuse("the units are w, d, h, m and s, largest first and each once")
                })?;
            let scale = UNITS[next_unit + position].seconds;
            next_unit += position + 1;
            seconds = number
                .checked_mul(scale)
                .and_then(|part| seconds.checked_add(part))
                .ok_or_else(|| refuse("it is too long"))?;
            rest = &after[suffix.len_utf8()..];
        }
        Ok(Self { seconds })
    }
}

/// Writes the period in the fewest parts, largest unit first, such as `1h30m`.
impl Display for Period {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.seconds == 0 {
            return formatter.write_str("0s");
        }
        let mut rest = self.seconds;
        for unit in UNITS {
            if rest >= unit.seconds {
                write!(formatter, "{}{}", rest / unit.seconds, unit.suffix)?;
                rest %= unit.seconds;
            }
        }
        Ok(())
    }
}

text_serde!(Period);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_period_adds_its_parts() {
        assert_eq!("24h".parse::<Period>().unwrap().seconds(), 86_400);
        assert_eq!("1h30m".parse::<Period>().unwrap().seconds(), 5400);
        assert_eq!("1w2d".parse::<Period>().unwrap().seconds(), 9 * 86_400);
        assert_eq!("0s".parse::<Period>().unwrap().seconds(), 0);
    }

    #[test]
    fn a_period_prints_in_the_fewest_parts() {
        assert_eq!(Period::from_seconds(5400).to_string(), "1h30m");
        assert_eq!(Period::from_seconds(86_400).to_string(), "1d");
        assert_eq!(Period::from_seconds(0).to_string(), "0s");
        assert_eq!(Period::from_seconds(90).to_string(), "1m30s");
    }

    #[test]
    fn a_period_names_units_largest_first_and_once() {
        for text in [
            "", "24", "h", "30m1h", "1h1h", "1.5h", "1 h", "1y", "-1h", "1H",
        ] {
            assert!(text.parse::<Period>().is_err(), "{text:?} was accepted");
        }
    }
}
