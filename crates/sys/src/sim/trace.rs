//! The ordered log of a simulated world.

use std::fmt::{self, Display};
use std::path::PathBuf;
use std::time::Duration;

use crate::clock::{Instant, Timestamp};
use crate::error::Result;
use crate::file::{Created, Entry, Found, Metadata};
use crate::host::Platform;
use crate::http::Response;
use crate::process::{Child, Exit};

/// Every step a world took, in order: each call to the [`Sys`](crate::Sys),
/// each wait that completed, and each kill, with its arguments and result.
/// Two runs of one seed have equal traces.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trace {
    steps: Vec<Step>,
}

/// One step of a [`Trace`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Which run of the world took it, counting from one.
    pub run: u32,
    /// The world's clock when it happened, since the world was built.
    pub time: Duration,
    /// The call or the event with its arguments and result, such as
    /// `write_new /work/a 3 bytes 9a7f… -> New`. File contents and bodies
    /// appear as their length and a hash.
    pub text: String,
}

impl Trace {
    /// The steps, in order.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// How many steps there are, which is also the index of the next one.
    #[must_use]
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    /// Whether the world took no step yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub(crate) fn push(&mut self, step: Step) {
        self.steps.push(step);
    }
}

/// Writes one step per line, with its index.
impl Display for Trace {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, step) in self.steps.iter().enumerate() {
            writeln!(formatter, "{index:>6} {step}")?;
        }
        Ok(())
    }
}

/// Writes the run, the time in seconds, and the text.
impl Display for Step {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let time = self.time;
        write!(
            formatter,
            "run {} {}.{:03}s {}",
            self.run,
            time.as_secs(),
            time.subsec_millis(),
            self.text
        )
    }
}

/// A short form of a result, for a step's text.
pub(crate) trait Describe {
    fn describe(&self) -> String;
}

/// Whether a variable of this name holds a credential, which a trace never
/// prints.
pub(crate) fn is_secret(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["TOKEN", "SECRET", "PASSWORD", "KEY"]
        .iter()
        .any(|word| upper.contains(word))
}

/// A 64-bit FNV-1a hash of `bytes`, enough to tell two contents apart in
/// simulation traces and bucket tags.
pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Bytes as their length and an FNV-1a hash, which is enough to tell two
/// contents apart in a trace.
pub(crate) fn bytes(bytes: &[u8]) -> String {
    format!("{} bytes {:016x}", bytes.len(), fnv1a(bytes))
}

impl<T: Describe> Describe for Result<T> {
    fn describe(&self) -> String {
        match self {
            Ok(value) => value.describe(),
            Err(error) => format!("error: {error}"),
        }
    }
}

impl<T: Describe> Describe for Option<T> {
    fn describe(&self) -> String {
        self.as_ref()
            .map_or_else(|| "none".to_owned(), Describe::describe)
    }
}

impl Describe for () {
    fn describe(&self) -> String {
        "ok".to_owned()
    }
}

impl Describe for Vec<u8> {
    fn describe(&self) -> String {
        bytes(self)
    }
}

impl Describe for Vec<Entry> {
    fn describe(&self) -> String {
        let names: Vec<&str> = self.iter().map(|entry| entry.name.as_str()).collect();
        format!("[{}]", names.join(", "))
    }
}

impl Describe for Found {
    fn describe(&self) -> String {
        match self {
            Self::File { mode } => format!("file mode={mode:o}"),
            Self::Link { target } => format!("link {}", target.display()),
            Self::Folder { entries, mode } => {
                format!("folder mode={mode:o} {}", entries.describe())
            }
            Self::Other => "other".to_owned(),
        }
    }
}

impl Describe for (Vec<u8>, u32) {
    fn describe(&self) -> String {
        format!("file {} mode={:o}", bytes(&self.0), self.1)
    }
}

impl Describe for u32 {
    fn describe(&self) -> String {
        format!("{self:o}")
    }
}

impl Describe for Metadata {
    fn describe(&self) -> String {
        format!(
            "{:?} {} bytes executable={} modified {}",
            self.kind, self.size, self.executable, self.modified
        )
    }
}

impl Describe for Box<dyn Child> {
    fn describe(&self) -> String {
        "started".to_owned()
    }
}

impl Describe for PathBuf {
    fn describe(&self) -> String {
        self.display().to_string()
    }
}

impl Describe for Vec<String> {
    fn describe(&self) -> String {
        format!("{self:?}")
    }
}

impl Describe for String {
    fn describe(&self) -> String {
        format!("{self:?}")
    }
}

impl Describe for Instant {
    fn describe(&self) -> String {
        format!("{:?}", self.duration_since(Self::default()))
    }
}

impl Describe for Timestamp {
    fn describe(&self) -> String {
        self.to_string()
    }
}

impl Describe for Platform {
    fn describe(&self) -> String {
        self.to_string()
    }
}

impl Describe for Created {
    fn describe(&self) -> String {
        format!("{self:?}")
    }
}

impl Describe for u16 {
    fn describe(&self) -> String {
        self.to_string()
    }
}

impl Describe for u64 {
    fn describe(&self) -> String {
        self.to_string()
    }
}

impl Describe for usize {
    fn describe(&self) -> String {
        self.to_string()
    }
}

impl Describe for bool {
    fn describe(&self) -> String {
        self.to_string()
    }
}

impl Describe for Response {
    fn describe(&self) -> String {
        format!("{} {}", self.status, bytes(&self.body))
    }
}

impl Describe for Exit {
    fn describe(&self) -> String {
        match self.status {
            Some(status) => format!("status {status}"),
            None => "signal".to_owned(),
        }
    }
}
