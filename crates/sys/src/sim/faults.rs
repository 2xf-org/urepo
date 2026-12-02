//! The faults a simulated world injects.

/// How often a fault happens: once in so many chances, or never.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Chance {
    one_in: u32,
}

impl Chance {
    /// The fault never happens.
    pub const NEVER: Self = Self { one_in: 0 };

    /// The fault happens once in `count` chances on average; `one_in(1)` is
    /// every time and `one_in(0)` is never.
    #[must_use]
    pub const fn one_in(count: u32) -> Self {
        Self { one_in: count }
    }

    pub(crate) const fn one_in_count(self) -> u32 {
        self.one_in
    }
}

/// When the process that runs the program is killed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kill {
    /// Never.
    #[default]
    Never,
    /// Just before the step with this index in the world's
    /// [`Trace`](crate::sim::Trace), which counts from zero across every run of
    /// the world. The step does not happen; every step before it did.
    AtStep(u64),
    /// Before any step, with this chance.
    Chance(Chance),
}

/// The faults a world injects, each drawn from the seed. The default is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Faults {
    /// When the process is killed. The program's future is dropped at that
    /// point, and the world keeps exactly what was written before.
    pub kill: Kill,
    /// A call that writes a file fails and changes nothing.
    pub write: Chance,
    /// A request gets a network error or no reply at all, and may or may not
    /// have reached the service first.
    pub reply: Chance,
    /// A spawned process is lost: its output stops, it writes nothing, and
    /// waiting for it fails.
    pub process: Chance,
}

impl Faults {
    /// No fault.
    pub const NONE: Self = Self {
        kill: Kill::Never,
        write: Chance::NEVER,
        reply: Chance::NEVER,
        process: Chance::NEVER,
    };

    /// Every kind of fault, often enough that a few hundred seeds see each
    /// one many times.
    #[must_use]
    pub const fn all() -> Self {
        Self {
            kill: Kill::Chance(Chance::one_in(200)),
            write: Chance::one_in(20),
            reply: Chance::one_in(10),
            process: Chance::one_in(10),
        }
    }
}
