//! The gate keys that `[environment.N]` sets and `[release.N]` may replace.

use serde::{Serialize, Serializer};
use toml_edit::Value;

use crate::config::reader::{Reader, STRING, Section};
use crate::model::{EnvironmentName, Gates, Period, TimeOfDay, Weekday, Window};

/// The keys of a window table.
const WINDOW_KEYS: [&str; 4] = ["days", "from", "to", "zone"];

/// The gate keys as written; each one left out keeps the value it replaces.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct GateTable {
    /// `after`: the preceding environment, or `false` for none.
    pub after: Option<After>,
    /// `soak`: the time live in the preceding environment.
    pub soak: Option<Period>,
    /// `window`: when a release may be applied.
    pub window: Option<Window>,
    /// `approvals`: approving reviews required.
    pub approvals: Option<u32>,
    /// `approvers`: accounts and teams whose reviews count.
    pub approvers: Option<Vec<String>>,
}

/// `after` as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum After {
    /// The environment a release follows.
    Environment(EnvironmentName),
    /// `false`: the release follows no environment, so its gate *after* is
    /// absent.
    Nothing,
}

/// Writes `after` as the file does: the environment's name, or `false`.
impl Serialize for After {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Environment(name) => name.serialize(serializer),
            Self::Nothing => serializer.serialize_bool(false),
        }
    }
}

impl GateTable {
    /// The keys this table reads.
    pub(crate) const KEYS: [&str; 5] = ["after", "soak", "window", "approvals", "approvers"];

    /// `base` with every key this table sets put in its place.
    #[must_use]
    pub fn over(&self, base: &Gates) -> Gates {
        Gates {
            after: match &self.after {
                Some(After::Environment(name)) => Some(name.clone()),
                Some(After::Nothing) => None,
                None => base.after.clone(),
            },
            soak: self.soak.or(base.soak),
            window: self.window.clone().or_else(|| base.window.clone()),
            approvals: self.approvals.unwrap_or(base.approvals),
            approvers: self
                .approvers
                .clone()
                .unwrap_or_else(|| base.approvers.clone()),
        }
    }

    /// The environment `after` names, when it names one.
    #[must_use]
    pub fn preceding(&self) -> Option<&EnvironmentName> {
        match &self.after {
            Some(After::Environment(name)) => Some(name),
            Some(After::Nothing) | None => None,
        }
    }

    /// Reads the gate keys of `section`; the caller checks which keys the
    /// section knows.
    pub(crate) fn read(reader: &mut Reader<'_>, section: &Section<'_>) -> Self {
        let approvers = reader.strings(section, "approvers");
        if let Some(approvers) = &approvers
            && approvers.iter().any(|approver| approver.trim().is_empty())
        {
            reader.invalid(
                section,
                "approvers",
                "an approver is a GitHub account or team, not an empty string",
            );
        }
        Self {
            after: read_after(reader, section),
            soak: reader.parsed(section, "soak"),
            window: read_window(reader, section),
            approvals: reader.integer(section, "approvals", 0),
            approvers,
        }
    }
}

/// Reads `after`: an environment's name, or `false`.
fn read_after(reader: &mut Reader<'_>, section: &Section<'_>) -> Option<After> {
    match reader.item(section, "after")?.as_value() {
        Some(Value::Boolean(follows)) if !*follows.value() => Some(After::Nothing),
        Some(Value::Boolean(_)) => {
            reader.invalid(
                section,
                "after",
                "`after` names an environment, or is `false` for none",
            );
            None
        }
        Some(Value::String(_)) => reader.parsed(section, "after").map(After::Environment),
        _ => {
            reader.wrong_type(section, "after", STRING);
            None
        }
    }
}

/// Reads the `window` table of `section`: `days`, `from`, `to` and `zone`,
/// all required.
fn read_window(reader: &mut Reader<'_>, section: &Section<'_>) -> Option<Window> {
    let window = reader.section(section, "window")?;
    reader.known_keys(&window, &WINDOW_KEYS);
    let days: Option<Vec<Weekday>> = reader.parsed_list(&window, "days");
    let days = reader.require(&window, "days", days);
    let from: Option<TimeOfDay> = reader.parsed(&window, "from");
    let from = reader.require(&window, "from", from);
    let to: Option<TimeOfDay> = reader.parsed(&window, "to");
    let to = reader.require(&window, "to", to);
    let zone = reader.string(&window, "zone");
    let zone = reader.require(&window, "zone", zone);
    if let Some(days) = &days {
        let mut sorted = days.clone();
        sorted.sort_unstable();
        sorted.dedup();
        if days.is_empty() || sorted.len() != days.len() {
            reader.invalid(
                &window,
                "days",
                "the days are at least one, each named once",
            );
        }
    }
    if let (Some(from), Some(to)) = (from, to)
        && from == to
    {
        reader.invalid(
            &window,
            "to",
            "a window closes at a different time than it opens",
        );
    }
    if let Some(zone) = &zone {
        let well_formed = !zone.is_empty()
            && zone.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '/' | '_' | '-' | '+')
            });
        if !well_formed {
            reader.invalid(
                &window,
                "zone",
                format!("`{zone}` is not an IANA time zone name such as `America/New_York`"),
            );
        }
    }
    Some(Window {
        days: days?,
        from: from?,
        to: to?,
        zone: zone?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_key_replaces_the_base_and_an_unset_one_keeps_it() {
        let base = Gates {
            after: Some("qa".parse().unwrap()),
            approvals: 1,
            approvers: vec!["felipe".to_owned()],
            ..Gates::default()
        };
        let table = GateTable {
            approvals: Some(2),
            soak: Some("1d".parse().unwrap()),
            ..GateTable::default()
        };
        let gates = table.over(&base);
        assert_eq!(gates.approvals, 2);
        assert_eq!(gates.approvers, ["felipe"]);
        assert_eq!(gates.after, base.after);
        assert_eq!(gates.soak, Some("1d".parse().unwrap()));
        let none = GateTable {
            after: Some(After::Nothing),
            ..GateTable::default()
        };
        assert_eq!(none.over(&base).after, None);
    }
}
