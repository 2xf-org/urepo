//! Release windows: the days and hours in which a release may be applied.

use std::fmt::{self, Display};
use std::str::FromStr;

use serde::Serialize;

use crate::model::names::name::NameError;
use crate::model::text::text_serde;

/// A day of the week, written with its first three letters in lower case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Weekday {
    /// `mon`.
    Monday,
    /// `tue`.
    Tuesday,
    /// `wed`.
    Wednesday,
    /// `thu`.
    Thursday,
    /// `fri`.
    Friday,
    /// `sat`.
    Saturday,
    /// `sun`.
    Sunday,
}

impl Weekday {
    /// Every day, from Monday.
    pub const ALL: [Self; 7] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
        Self::Sunday,
    ];

    /// The day as a window writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Monday => "mon",
            Self::Tuesday => "tue",
            Self::Wednesday => "wed",
            Self::Thursday => "thu",
            Self::Friday => "fri",
            Self::Saturday => "sat",
            Self::Sunday => "sun",
        }
    }

    /// The day before this one.
    #[must_use]
    pub const fn previous(self) -> Self {
        match self {
            Self::Monday => Self::Sunday,
            Self::Tuesday => Self::Monday,
            Self::Wednesday => Self::Tuesday,
            Self::Thursday => Self::Wednesday,
            Self::Friday => Self::Thursday,
            Self::Saturday => Self::Friday,
            Self::Sunday => Self::Saturday,
        }
    }
}

impl FromStr for Weekday {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        Self::ALL
            .into_iter()
            .find(|day| day.as_str() == text)
            .ok_or_else(|| {
                NameError::new(
                    text,
                    "day",
                    "a day is one of mon, tue, wed, thu, fri, sat, sun",
                )
            })
    }
}

impl Display for Weekday {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A time of day on a 24-hour clock, written `HH:MM`, such as `01:00`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeOfDay {
    /// The hour, from 0 to 23.
    pub hour: u8,
    /// The minute, from 0 to 59.
    pub minute: u8,
}

impl FromStr for TimeOfDay {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let refuse = || NameError::new(text, "time", "a time is `HH:MM` from 00:00 to 23:59");
        let (hour, minute) = text.split_once(':').ok_or_else(refuse)?;
        let two_digits = |part: &str| {
            part.len() == 2 && part.chars().all(|character| character.is_ascii_digit())
        };
        if !two_digits(hour) || !two_digits(minute) {
            return Err(refuse());
        }
        let hour: u8 = hour.parse().map_err(|_| refuse())?;
        let minute: u8 = minute.parse().map_err(|_| refuse())?;
        if hour > 23 || minute > 59 {
            return Err(refuse());
        }
        Ok(Self { hour, minute })
    }
}

impl Display for TimeOfDay {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:02}:{:02}", self.hour, self.minute)
    }
}

text_serde!(Weekday, TimeOfDay);

/// The days and hours, in one time zone, in which a release may be applied.
///
/// A window opens at `from` on each of its days and closes at `to`. When `to`
/// is earlier than `from`, the window runs past midnight and closes on the
/// next day, so `{ days = ["sat"], from = "22:00", to = "02:00" }` is open
/// from Saturday 22:00 to Sunday 02:00.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Window {
    /// The days on which the window opens.
    pub days: Vec<Weekday>,
    /// When it opens.
    pub from: TimeOfDay,
    /// When it closes; never equal to `from`.
    pub to: TimeOfDay,
    /// The IANA name of the time zone `from` and `to` are read in, such as
    /// `America/New_York`.
    pub zone: String,
}

impl Window {
    /// Whether the window is open at `time` on `day`, both read in its zone.
    #[must_use]
    pub fn admits(&self, day: Weekday, time: TimeOfDay) -> bool {
        if self.from < self.to {
            self.days.contains(&day) && self.from <= time && time < self.to
        } else {
            (self.days.contains(&day) && self.from <= time)
                || (self.days.contains(&day.previous()) && time < self.to)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(text: &str) -> TimeOfDay {
        text.parse().unwrap()
    }

    fn window(days: &[Weekday], from: &str, to: &str) -> Window {
        Window {
            days: days.to_vec(),
            from: time(from),
            to: time(to),
            zone: "America/New_York".to_owned(),
        }
    }

    #[test]
    fn a_time_of_day_is_two_digits_a_colon_and_two_digits() {
        assert_eq!(time("01:00"), TimeOfDay { hour: 1, minute: 0 });
        assert_eq!(time("23:59").to_string(), "23:59");
        for text in ["1:00", "24:00", "12:60", "12-00", "12:0", "noon", ""] {
            assert!(text.parse::<TimeOfDay>().is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn a_day_is_three_lower_case_letters() {
        assert_eq!("sat".parse::<Weekday>().unwrap(), Weekday::Saturday);
        assert!("Sat".parse::<Weekday>().is_err());
        assert!("saturday".parse::<Weekday>().is_err());
    }

    #[test]
    fn a_window_admits_its_hours_on_its_days() {
        let weekend = window(&[Weekday::Saturday, Weekday::Sunday], "01:00", "06:00");
        assert!(weekend.admits(Weekday::Saturday, time("01:00")));
        assert!(weekend.admits(Weekday::Sunday, time("05:59")));
        assert!(!weekend.admits(Weekday::Sunday, time("06:00")));
        assert!(!weekend.admits(Weekday::Saturday, time("00:59")));
        assert!(!weekend.admits(Weekday::Tuesday, time("02:00")));
    }

    #[test]
    fn a_window_that_ends_before_it_starts_closes_the_next_day() {
        let saturday_night = window(&[Weekday::Saturday], "22:00", "02:00");
        assert!(saturday_night.admits(Weekday::Saturday, time("23:00")));
        assert!(saturday_night.admits(Weekday::Sunday, time("01:59")));
        assert!(!saturday_night.admits(Weekday::Sunday, time("22:30")));
        assert!(!saturday_night.admits(Weekday::Saturday, time("01:00")));
    }
}
