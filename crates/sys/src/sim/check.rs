//! The harness that runs a scenario over many seeds.

use std::env;
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::thread;

use crate::sim::trace::Trace;
use crate::sim::world::World;

/// How many seeds a simulation test runs when `UREPO_SEEDS` is not set:
/// 200 in a debug build, so that `cargo test` stays quick, and 1000 in a
/// build with optimizations. Continuous integration sets `UREPO_SEEDS` for its long
/// runs.
pub const DEFAULT_SEEDS: u64 = if cfg!(debug_assertions) { 200 } else { 1000 };

/// The seeds a simulation test runs: `0..UREPO_SEEDS`, with
/// [`DEFAULT_SEEDS`] when the variable is not set, or the one seed of
/// `UREPO_SEED`.
///
/// # Panics
///
/// When a variable is not a number.
#[must_use]
pub fn seeds() -> Range<u64> {
    match replayed() {
        Some(seed) => seed..seed + 1,
        None => 0..seed_from("UREPO_SEEDS").unwrap_or(DEFAULT_SEEDS),
    }
}

/// Runs `scenario` once for each of [`seeds`], each time on a new [`World`]
/// of that seed, and stops at the first that panics.
///
/// `UREPO_SEED=<seed>` runs that one seed alone and prints its trace
/// whether it passes or not. When a seed fails, the harness prints the seed,
/// how to replay it, and its world's trace, and the panic goes on to fail
/// the test.
///
/// # Panics
///
/// When a scenario panics, or when a variable is not a number.
pub fn check(scenario: impl Fn(&mut World)) {
    check_seeds(seeds(), scenario, replayed().is_some());
}

/// The one seed `UREPO_SEED` asks to replay.
fn replayed() -> Option<u64> {
    seed_from("UREPO_SEED")
}

fn check_seeds(seeds: Range<u64>, scenario: impl Fn(&mut World), replaying: bool) {
    for seed in seeds {
        let mut world = World::new(seed);
        let report = Report {
            seed,
            trace: world.shared_trace(),
        };
        scenario(&mut world);
        if replaying {
            eprintln!("seed {seed} passed; its trace:\n{}", report.trace());
        }
    }
}

/// Prints a failing seed and its trace while the scenario's panic unwinds.
struct Report {
    seed: u64,
    trace: Arc<Mutex<Trace>>,
}

impl Report {
    fn trace(&self) -> String {
        self.trace.lock().map_or_else(
            |_| "(the trace is unavailable)".to_owned(),
            |trace| trace.to_string(),
        )
    }
}

impl Drop for Report {
    fn drop(&mut self) {
        if thread::panicking() {
            eprintln!(
                "simulation failed at seed {seed}; replay it with UREPO_SEED={seed}\n{trace}",
                seed = self.seed,
                trace = self.trace()
            );
        }
    }
}

fn seed_from(variable: &str) -> Option<u64> {
    let value = env::var(variable).ok()?;
    let seed = value
        .trim()
        .parse()
        .unwrap_or_else(|_| panic!("{variable} must be a whole number, not {value:?}"));
    Some(seed)
}
