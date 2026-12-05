//! `urepo_sys::replace` under a kill at every step and under write faults:
//! the file holds the old bytes or the new ones, and the next replace
//! removes no file that it did not make.

use std::path::Path;
use std::time::Duration;

use urepo_sys::sim::{Chance, Faults, Kill, Outcome, World};
use urepo_sys::{PARTIAL, Sys};

const FILE: &str = "/work/state/urepo.lock";

/// A world whose file holds `old`.
fn world(seed: u64) -> World {
    let mut world = World::new(seed);
    world.files_mut().write(FILE, "old");
    world
}

fn replace(sys: &dyn Sys, bytes: &str) -> urepo_sys::Result<()> {
    urepo_sys::replace(sys, Path::new(FILE), bytes.as_bytes())
}

/// The names in the file's folder that end like a temporary file.
fn temporary_files(world: &mut World) -> Vec<String> {
    let names = world
        .run(async |sys| sys.list(Path::new("/work/state")))
        .finished()
        .expect("the run is not killed")
        .expect("the folder exists");
    names
        .into_iter()
        .map(|entry| entry.name)
        .filter(|name| name.ends_with(PARTIAL))
        .collect()
}

/// Replaces the file with `newest` once no fault is left, and checks that
/// the replace adds no temporary file and removes none that it did not
/// make.
fn replace_again_removes_nothing_else(world: &mut World, context: &str) {
    world.set_faults(Faults::NONE);
    world.advance(Duration::from_secs(2 * 60 * 60));
    let before = temporary_files(world);
    let replaced = world.run(async |sys| replace(sys, "newest"));
    assert_eq!(replaced, Outcome::Finished(Ok(())), "{context}");
    assert_eq!(world.files().read(FILE), Some(&b"newest"[..]), "{context}");
    assert_eq!(temporary_files(world), before, "{context}");
}

#[test]
fn a_kill_at_any_step_leaves_the_old_bytes_or_the_new_ones() {
    let mut whole = world(0);
    let outcome = whole.run(async |sys| replace(sys, "new"));
    assert_eq!(outcome, Outcome::Finished(Ok(())));
    let steps = whole.trace().len();
    assert!(steps >= 3, "a replace writes, renames and looks for strays");
    let mut strays = 0;
    for step in 0..=steps {
        let mut world = world(0);
        world.set_faults(Faults {
            kill: Kill::AtStep(step as u64),
            ..Faults::NONE
        });
        world.run(async |sys| replace(sys, "new"));
        let context = format!("killed at step {step}");
        let bytes = world.files().read(FILE).map(<[u8]>::to_vec);
        assert!(
            bytes == Some(b"old".to_vec()) || bytes == Some(b"new".to_vec()),
            "{context}: the file holds {bytes:?}"
        );
        world.set_faults(Faults::NONE);
        strays += temporary_files(&mut world).len();
        replace_again_removes_nothing_else(&mut world, &context);
    }
    assert!(
        strays > 0,
        "a kill between the write and the rename leaves a stray"
    );
}

#[test]
fn a_failed_write_or_rename_leaves_the_old_bytes_and_reports_it() {
    let (mut failed, mut strays) = (0, 0);
    for seed in 0..200 {
        let mut world = world(seed);
        world.set_faults(Faults {
            write: Chance::one_in(2),
            ..Faults::NONE
        });
        let outcome = world.run(async |sys| replace(sys, "new"));
        let context = format!("seed {seed}");
        let expected: &[u8] = match outcome {
            Outcome::Finished(Ok(())) => b"new",
            Outcome::Finished(Err(_)) => {
                failed += 1;
                b"old"
            }
            Outcome::Killed => panic!("{context}: no kill was asked for"),
        };
        assert_eq!(world.files().read(FILE), Some(expected), "{context}");
        world.set_faults(Faults::NONE);
        strays += temporary_files(&mut world).len();
        replace_again_removes_nothing_else(&mut world, &context);
    }
    assert!(failed > 0, "some seeds fail the write or the rename");
    assert!(
        strays > 0,
        "some seeds fail the rename and the removal after it"
    );
}

#[test]
fn a_file_named_like_a_temporary_file_stays() {
    let mut world = world(4);
    let theirs = urepo_sys::partial(Path::new(FILE), 7);
    world.files_mut().write(&theirs, "a file of a person");
    world.advance(Duration::from_secs(365 * 24 * 60 * 60));
    let outcome = world.run(async |sys| replace(sys, "new"));
    assert_eq!(outcome, Outcome::Finished(Ok(())));
    let placed = world.run(async |sys| {
        urepo_sys::place_folder::<urepo_sys::Error>(sys, Path::new("/work/state/out"), |_| Ok(()))
    });
    assert!(matches!(placed, Outcome::Finished(Ok(_))), "{placed:?}");
    assert_eq!(temporary_files(&mut world), [".0000000000000007.partial"]);
    assert_eq!(
        world.files().read(&theirs),
        Some(&b"a file of a person"[..])
    );
}

#[test]
fn a_missing_folder_is_created() {
    let mut world = World::new(1);
    let outcome = world.run(async |sys| replace(sys, "new"));
    assert_eq!(outcome, Outcome::Finished(Ok(())));
    assert_eq!(world.files().read(FILE), Some(&b"new"[..]));
}

#[test]
fn placing_a_folder_cleans_up_on_populate_error_and_reports_the_error() {
    let mut world = World::new(3);
    world.files_mut().write("/work/state/keep", "x");
    let outcome = world.run(async |sys| {
        urepo_sys::place_folder(sys, Path::new("/work/state/out"), |staging| {
            sys.write_new(&staging.join("half"), b"half")
                .expect("writes half");
            Err::<(), urepo_sys::Error>(urepo_sys::Error::Host {
                reason: "bad archive".to_owned(),
            })
        })
    });
    assert_eq!(
        outcome,
        Outcome::Finished(Err(urepo_sys::Error::Host {
            reason: "bad archive".to_owned(),
        }))
    );
    assert!(world.files().read("/work/state/out/half").is_none());
    assert!(temporary_files(&mut world).is_empty());
}

#[test]
fn placing_a_folder_under_a_kill_leaves_it_absent_or_whole() {
    let target = Path::new("/work/state/placed");
    let populate = |sys: &dyn Sys| {
        urepo_sys::place_folder(sys, target, |staging| -> urepo_sys::Result<()> {
            sys.write_new(&staging.join("a"), b"one")?;
            sys.write_new(&staging.join("b"), b"two")?;
            Ok(())
        })
    };
    let mut whole = World::new(5);
    whole.files_mut().write("/work/state/keep", "x");
    assert_eq!(
        whole.run(async |sys| populate(sys)),
        Outcome::Finished(Ok(urepo_sys::Created::New))
    );
    let steps = whole.trace().len();
    for step in 0..=steps {
        let mut world = World::new(5);
        world.files_mut().write("/work/state/keep", "x");
        world.set_faults(Faults {
            kill: Kill::AtStep(step as u64),
            ..Faults::NONE
        });
        world.run(async |sys| populate(sys));
        let a = world
            .files()
            .read("/work/state/placed/a")
            .map(<[u8]>::to_vec);
        let b = world
            .files()
            .read("/work/state/placed/b")
            .map(<[u8]>::to_vec);
        assert!(
            (a.is_none() && b.is_none())
                || (a == Some(b"one".to_vec()) && b == Some(b"two".to_vec())),
            "killed at step {step}: a={a:?} b={b:?}"
        );
    }
}

#[test]
fn placing_a_folder_that_already_appeared_returns_existed() {
    let mut world = World::new(7);
    world.files_mut().write("/work/state/placed/a", "winner");
    let outcome = world.run(async |sys| {
        urepo_sys::place_folder(sys, Path::new("/work/state/placed"), |staging| {
            sys.write_new(&staging.join("a"), b"loser")?;
            Ok::<(), urepo_sys::Error>(())
        })
    });
    assert_eq!(outcome, Outcome::Finished(Ok(urepo_sys::Created::Existed)));
    assert_eq!(
        world.files().read("/work/state/placed/a"),
        Some(&b"winner"[..])
    );
    assert!(temporary_files(&mut world).is_empty());
}
