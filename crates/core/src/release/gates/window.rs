//! The gate *window*: the wall clock, read in the window's time zone, is inside the window.
//!
//! The zones come from the IANA database that `jiff` compiles into the
//! binary, so a window reads the same on every machine and in the simulator.

use jiff::civil;
use jiff::tz::TimeZone;
use urepo_sys::{Sys, Timestamp};

use crate::model::{Gate, TimeOfDay, Weekday, Window};
use crate::release::gates::gate_report::{self, GateReport, GateState};
use crate::release::gates::main_settings::MainSettings;
use crate::release::reconciler::desired::Desired;
use crate::release::subject::Subject;

/// The gate *window*: the wall clock is inside the window, in its zone.
pub(super) fn evaluate(
    sys: &dyn Sys,
    subject: &Subject<'_>,
    desired: &Desired,
    settings: Option<&MainSettings>,
) -> GateReport {
    let configured = match settings {
        Some(settings) => settings.window.as_ref(),
        None if subject.environment.auto => None,
        None => {
            return GateReport::new(
                Gate::Window,
                GateState::Held,
                gate_report::no_table_on_main(subject),
            );
        }
    };
    let Some(window) = configured else {
        return GateReport::new(Gate::Window, GateState::Absent, "no window is set");
    };
    if let Some(report) = gate_report::waived(Gate::Window, desired) {
        return report;
    }
    let wall = sys.wall();
    match admits(window, wall) {
        Ok(true) => GateReport::new(
            Gate::Window,
            GateState::Passed,
            format!("{wall} is inside the window"),
        ),
        Ok(false) => GateReport::new(
            Gate::Window,
            GateState::Held,
            format!("{wall} is outside the window"),
        ),
        Err(reason) => GateReport::new(Gate::Window, GateState::Held, reason),
    }
}

/// Whether `window` is open at `wall`, read in the window's zone, or why the
/// zone cannot be read.
pub(crate) fn admits(window: &Window, wall: Timestamp) -> Result<bool, String> {
    let zone = TimeZone::get(&window.zone)
        .map_err(|_| format!("`{}` is not a time zone urepo knows", window.zone))?;
    let seconds = i64::try_from(wall.unix_seconds())
        .map_err(|_| format!("the clock reads {wall}, past what urepo can place in a zone"))?;
    let instant = jiff::Timestamp::from_second(seconds)
        .map_err(|_| format!("the clock reads {wall}, past what urepo can place in a zone"))?;
    let local = instant.to_zoned(zone);
    let time = TimeOfDay {
        hour: u8::try_from(local.hour()).expect("an hour is from 0 to 23"),
        minute: u8::try_from(local.minute()).expect("a minute is from 0 to 59"),
    };
    Ok(window.admits(weekday(local.weekday()), time))
}

/// The day as a window names it.
const fn weekday(day: civil::Weekday) -> Weekday {
    match day {
        civil::Weekday::Monday => Weekday::Monday,
        civil::Weekday::Tuesday => Weekday::Tuesday,
        civil::Weekday::Wednesday => Weekday::Wednesday,
        civil::Weekday::Thursday => Weekday::Thursday,
        civil::Weekday::Friday => Weekday::Friday,
        civil::Weekday::Saturday => Weekday::Saturday,
        civil::Weekday::Sunday => Weekday::Sunday,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn weekend_nights() -> Window {
        Window {
            days: vec![Weekday::Saturday, Weekday::Sunday],
            from: "01:00".parse().unwrap(),
            to: "06:00".parse().unwrap(),
            zone: "America/New_York".to_owned(),
        }
    }

    fn at(seconds: u64) -> Timestamp {
        Timestamp::from_unix(Duration::from_secs(seconds))
    }

    #[test]
    fn a_window_is_read_in_its_zone_not_in_utc() {
        // 2026-12-05T07:00:00Z is Saturday 02:00 in New York, inside the window.
        assert_eq!(admits(&weekend_nights(), at(1_796_454_000)), Ok(true));
        // 2026-12-05T02:00:00Z is Friday 21:00 in New York, outside it.
        assert_eq!(admits(&weekend_nights(), at(1_796_436_000)), Ok(false));
    }

    #[test]
    fn daylight_saving_time_moves_the_window_in_utc() {
        // 2026-07-04T06:00:00Z is Saturday 02:00 in New York, under EDT.
        assert_eq!(admits(&weekend_nights(), at(1_783_144_800)), Ok(true));
        // 2026-07-04T10:00:00Z is Saturday 06:00 in New York, closed.
        assert_eq!(admits(&weekend_nights(), at(1_783_159_200)), Ok(false));
    }

    #[test]
    fn an_unknown_zone_is_refused() {
        let mut window = weekend_nights();
        window.zone = "Mars/Olympus".to_owned();
        assert!(admits(&window, at(0)).is_err());
    }
}
