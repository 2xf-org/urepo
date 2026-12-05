//! The simulated world: determinism, kills, faults, and restarts.

use std::path::Path;
use std::time::Duration;

use futures::StreamExt;
use futures::future::{self, Either};
use futures::stream::FuturesUnordered;
use urepo_sys::sim::{self, Behaviour, Chance, Faults, Kill, Outcome, World};
use urepo_sys::{Command, Created, Error, Method, Request, Response, Sys, Timestamp};

fn shell(script: &str) -> Command {
    Command {
        variables: [("PATH".to_owned(), "/usr/bin".to_owned())].into(),
        ..Command::shell(script, "/work".into())
    }
}

fn get(url: &str) -> Request {
    Request {
        method: Method::Get,
        url: url.to_owned(),
        headers: Vec::new(),
        body: Vec::new(),
    }
}

fn ok(body: &str) -> Response {
    Response {
        status: 200,
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
    }
}

/// Gives `world` the build script and the service that the sample program
/// needs.
fn set_up(world: &mut World) {
    world.process(|invocation| {
        (invocation.script() == Some("cargo build")).then(|| {
            Behaviour::exit(0)
                .stdout("compiling\n")
                .stderr("warning\n")
                .stdout("done\n")
                .writes("target/urepo", "binary")
        })
    });
    world.serve("https://example.test/", |_: &Request, _: Timestamp| {
        ok("pong")
    });
}

fn sample_world(seed: u64) -> World {
    let mut world = World::new(seed);
    set_up(&mut world);
    world
}

/// Several concurrent sleeps, file writes, a process, and a request, in the
/// order in which they finish.
async fn sample(sys: &dyn Sys) -> Vec<String> {
    let work = FuturesUnordered::new();
    for (name, millis) in [("a", 30), ("b", 30), ("c", 10), ("d", 20)] {
        work.push(Box::pin(async move {
            sys.sleep(Duration::from_millis(millis)).await;
            let path = format!("/work/{name}");
            let created = sys.write_new(Path::new(&path), name.as_bytes());
            format!("{name} {created:?}")
        }) as urepo_sys::BoxFuture<'_, String>);
    }
    work.push(Box::pin(async move {
        let mut child = match sys.spawn(shell("cargo build")) {
            Ok(child) => child,
            Err(error) => return format!("build Err({error})"),
        };
        match child.finish().await {
            Ok(finished) => format!(
                "build Ok({:?}) {}",
                finished.exit.status,
                String::from_utf8_lossy(&finished.interleaved())
            ),
            Err(error) => format!("build Err({error:?}) "),
        }
    }));
    work.push(Box::pin(async move {
        let response = sys.http(get("https://example.test/ping")).await;
        format!("request {:?}", response.map(|response| response.body))
    }));
    work.collect().await
}

#[test]
fn one_seed_runs_the_sample_identically_twice() {
    let mut first = sample_world(42);
    let mut second = sample_world(42);
    let first_order = first.run(sample).finished();
    let second_order = second.run(sample).finished();
    assert_eq!(first_order, second_order);
    assert_eq!(first.trace(), second.trace());
    assert_eq!(first.files(), second.files());
    assert!(first.trace().len() > 10, "the sample takes many steps");
}

#[test]
fn another_seed_runs_the_sample_differently() {
    let mut reference = sample_world(0);
    reference.run(sample);
    let differs = (1..20).any(|seed| {
        let mut world = sample_world(seed);
        world.run(sample);
        world.trace() != reference.trace()
    });
    assert!(differs, "some seed orders or times the sample differently");
}

#[test]
fn the_sample_finishes_its_work() {
    sim::check(|world| {
        set_up(world);
        let order = world
            .run(sample)
            .finished()
            .expect("nothing kills the sample");
        assert_eq!(order.len(), 6);
        assert!(order.contains(&"request Ok([112, 111, 110, 103])".to_owned()));
        assert!(
            order
                .iter()
                .any(|done| done.starts_with("build Ok(Some(0)) "))
        );
        assert_eq!(
            world.files().read("/work/target/urepo"),
            Some(&b"binary"[..])
        );
    });
}

#[test]
fn a_sleep_moves_only_the_virtual_clock() {
    let mut world = World::new(1);
    let elapsed = world.run(async |sys| {
        let start = sys.now();
        sys.sleep(Duration::from_secs(3600)).await;
        sys.now().duration_since(start)
    });
    assert_eq!(elapsed, Outcome::Finished(Duration::from_secs(3600)));
}

#[test]
fn waits_that_are_due_together_complete_in_an_order_the_seed_picks() {
    let order = |seed| {
        let mut world = World::new(seed);
        world
            .run(async |sys| {
                let mut work: FuturesUnordered<_> = (0..4)
                    .map(|index| async move {
                        sys.sleep(Duration::from_millis(5)).await;
                        index
                    })
                    .collect();
                let mut order = Vec::new();
                while let Some(index) = work.next().await {
                    order.push(index);
                }
                order
            })
            .finished()
            .expect("nothing kills the run")
    };
    let orders: Vec<Vec<i32>> = (0..20).map(order).collect();
    assert_eq!(orders[3], order(3));
    assert!(orders.iter().any(|seen| seen != &orders[0]));
}

/// Writes a record under a temporary name and renames it into place.
async fn publish(sys: &dyn Sys) -> urepo_sys::Result<()> {
    let temporary = Path::new("/store/.record.tmp");
    sys.remove(temporary)?;
    sys.write_new(temporary, b"the whole record")?;
    sys.rename(temporary, Path::new("/store/record"))
}

#[test]
fn a_kill_at_every_step_leaves_the_record_before_or_after() {
    let mut complete = World::new(7);
    complete.run(publish);
    let steps = complete.trace().len();
    let finished = complete.files().read("/store/record").map(<[u8]>::to_vec);
    assert_eq!(finished.as_deref(), Some(&b"the whole record"[..]));

    for step in 0..=steps {
        let mut world = World::new(7);
        world.set_faults(Faults {
            kill: Kill::AtStep(u64::try_from(step).expect("a step index fits a u64")),
            ..Faults::NONE
        });
        let outcome = world.run(publish);
        assert_eq!(
            outcome == Outcome::Killed,
            step < steps,
            "kill at step {step}"
        );
        let record = world.files().read("/store/record").map(<[u8]>::to_vec);
        assert!(
            record.is_none() || record == finished,
            "kill at step {step}"
        );
        if outcome == Outcome::Killed {
            assert_eq!(world.trace().steps()[step].text, "killed");
        }
        world.set_faults(Faults::NONE);
        let recovered = world.run(publish);
        assert_eq!(
            recovered,
            Outcome::Finished(Ok(())),
            "recovery after step {step}"
        );
        assert_eq!(
            world.files().read("/store/record").map(<[u8]>::to_vec),
            finished
        );
    }
}

#[test]
fn racing_writers_leave_one_whole_file_across_kills() {
    let race = async |sys: &dyn Sys| {
        let writer = |bytes: &'static [u8]| async move {
            sys.sleep(Duration::from_millis(1)).await;
            sys.write_new(Path::new("/store/key"), bytes)
        };
        future::join(writer(b"first writer"), writer(b"second writer")).await
    };
    sim::check(|world| {
        world.set_faults(Faults {
            kill: Kill::Chance(Chance::one_in(4)),
            ..Faults::NONE
        });
        let outcome = world.run(race);
        let content = world.files().read("/store/key").map(<[u8]>::to_vec);
        match outcome {
            Outcome::Finished((first, second)) => {
                let created = [first, second]
                    .into_iter()
                    .filter(|created| created == &Ok(Created::New))
                    .count();
                assert_eq!(created, 1, "exactly one writer creates the file");
            }
            Outcome::Killed => {}
        }
        assert!(
            content.is_none()
                || content.as_deref() == Some(&b"first writer"[..])
                || content.as_deref() == Some(&b"second writer"[..])
        );
    });
}

#[test]
fn a_restarted_world_keeps_its_files_and_its_services() {
    #[derive(Default)]
    struct Counter {
        requests: u32,
    }
    impl sim::Service for Counter {
        fn answer(&mut self, _: &Request, _: Timestamp) -> Response {
            self.requests += 1;
            ok(&self.requests.to_string())
        }
    }
    let mut world = World::new(3);
    world.serve("https://count.test/", Counter::default());
    let first = world.run(async |sys| {
        sys.write_new(Path::new("kept"), b"1")?;
        sys.http(get("https://count.test/")).await
    });
    world.advance(Duration::from_secs(60));
    let second = world.run(async |sys| {
        let kept = sys.read(Path::new("/work/kept"))?;
        let response = sys.http(get("https://count.test/")).await?;
        Ok::<_, Error>((kept, response.body))
    });
    assert_eq!(
        first.finished().map(|response| response.map(|it| it.body)),
        Some(Ok(b"1".to_vec()))
    );
    assert_eq!(
        second,
        Outcome::Finished(Ok((b"1".to_vec(), b"2".to_vec())))
    );
    let counter: &mut Counter = world
        .service_mut("https://count.test/")
        .expect("the counter is served");
    assert_eq!(counter.requests, 2);
}

#[test]
fn an_unhandled_script_fails_as_a_missing_program() {
    let mut world = World::new(5);
    let outcome = world.run(async |sys| {
        let mut child = sys
            .spawn(shell("missing --flag"))
            .expect("the shell starts");
        let finished = child.finish().await.expect("the shell ends");
        let other = sys.spawn(Command {
            program: "missing".to_owned(),
            ..shell("")
        });
        (
            String::from_utf8(finished.stderr()),
            finished.exit.status,
            other.is_err(),
        )
    });
    let expected = (
        Ok("sh: missing: command not found\n".to_owned()),
        Some(127),
        true,
    );
    assert_eq!(outcome, Outcome::Finished(expected));
}

#[test]
fn a_stopped_process_writes_nothing() {
    let mut world = World::new(9);
    world.process(|_| {
        Some(
            Behaviour::exit(0)
                .writes("out", "x")
                .lasting(Duration::from_secs(10)),
        )
    });
    let outcome = world.run(async |sys| {
        let mut child = sys.spawn(shell("long")).expect("the process starts");
        sys.sleep(Duration::from_secs(1)).await;
        child.stop().expect("the process stops");
        child.finish().await.map(|finished| finished.exit)
    });
    assert_eq!(
        outcome,
        Outcome::Finished(Ok(urepo_sys::Exit { status: None }))
    );
    assert_eq!(world.files().read("/work/out"), None);
}

#[test]
fn a_write_fault_fails_the_write_and_changes_nothing() {
    let mut world = World::new(11);
    world.set_faults(Faults {
        write: Chance::one_in(1),
        ..Faults::NONE
    });
    let outcome = world.run(async |sys| sys.write_new(Path::new("a"), b"x"));
    let Outcome::Finished(Err(Error::File { action, .. })) = outcome else {
        panic!("the write fails, not {outcome:?}");
    };
    assert_eq!(action, "write");
    assert_eq!(world.files().paths().count(), 0);
}

#[test]
fn a_reply_fault_loses_or_breaks_the_reply_and_may_reach_the_service() {
    #[derive(Default)]
    struct Counter {
        requests: u32,
    }
    impl sim::Service for Counter {
        fn answer(&mut self, _: &Request, _: Timestamp) -> Response {
            self.requests += 1;
            ok("")
        }
    }
    let mut errors = 0;
    let mut lost = 0;
    let mut reached = 0;
    for seed in 0..64 {
        let mut world = World::new(seed);
        world.serve("https://bucket.test/", Counter::default());
        world.set_faults(Faults {
            reply: Chance::one_in(1),
            ..Faults::NONE
        });
        let outcome = world.run(async |sys| {
            let reply = sys.http(get("https://bucket.test/key"));
            let timeout = sys.sleep(Duration::from_secs(30));
            match future::select(reply, timeout).await {
                Either::Left((reply, _)) => Some(reply),
                Either::Right(((), _)) => None,
            }
        });
        match outcome.finished().expect("nothing kills the run") {
            Some(Err(Error::Network { .. })) => errors += 1,
            None => lost += 1,
            Some(other) => panic!("seed {seed} got a reply through a reply fault: {other:?}"),
        }
        let counter: &mut Counter = world.service_mut("https://bucket.test/").expect("served");
        reached += counter.requests;
    }
    assert!(
        errors > 0 && lost > 0,
        "{errors} errors and {lost} lost replies"
    );
    assert!(
        reached > 0 && reached < 64,
        "{reached} requests reached the service"
    );
}

#[test]
fn a_process_fault_loses_the_process_and_its_files() {
    let mut world = World::new(13);
    world.process(|_| Some(Behaviour::exit(0).writes("out", "x")));
    world.set_faults(Faults {
        process: Chance::one_in(1),
        ..Faults::NONE
    });
    let outcome = world.run(async |sys| {
        let mut child = sys
            .spawn(shell("build"))
            .expect("a lost process still starts");
        child.finish().await
    });
    let Outcome::Finished(Err(Error::Process { reason, .. })) = outcome else {
        panic!("waiting for a lost process fails, not {outcome:?}");
    };
    assert_eq!(reason, "the process was lost");
    assert_eq!(world.files().read("/work/out"), None);
}

#[test]
fn a_kill_chance_kills_some_seeds() {
    let killed = (0..100)
        .filter(|seed| {
            let mut world = sample_world(*seed);
            world.set_faults(Faults {
                kill: Kill::Chance(Chance::one_in(20)),
                ..Faults::NONE
            });
            world.run(sample) == Outcome::Killed
        })
        .count();
    assert!(
        killed > 0 && killed < 100,
        "{killed} of 100 seeds were killed"
    );
}

#[test]
fn a_run_without_faults_never_sees_one() {
    sim::check(|world| {
        set_up(world);
        let order = world
            .run(sample)
            .finished()
            .expect("nothing kills the sample");
        assert!(order.iter().all(|done| !done.contains("Err")), "{order:?}");
        assert!(
            world
                .trace()
                .steps()
                .iter()
                .all(|step| step.text != "killed")
        );
    });
}

#[test]
fn every_fault_together_still_replays_from_the_seed() {
    let replay = |seed| {
        let mut world = sample_world(seed);
        world.set_faults(Faults::all());
        world.run(async |sys| {
            let timeout = sys.sleep(Duration::from_secs(60));
            let sampled = Box::pin(sample(sys));
            matches!(future::select(sampled, timeout).await, Either::Left(_))
        });
        world.trace()
    };
    for seed in sim::seeds() {
        assert_eq!(replay(seed), replay(seed), "seed {seed}");
    }
}

#[test]
fn a_simulated_link_reads_as_its_target_and_is_not_followed() {
    let mut world = World::new(3);
    world.files_mut().write("/repo/a/x", "x");
    world.files_mut().link("../a", "/repo/d/afolder");
    let read = world
        .run(async |sys| {
            (
                sys.read_link(Path::new("/repo/d/afolder")),
                sys.read_link(Path::new("/repo/a/x")).is_err(),
                sys.read_link(Path::new("/repo/none")),
            )
        })
        .finished()
        .unwrap();
    assert_eq!(read.0, Ok(Path::new("../a").to_path_buf()));
    assert!(read.1);
    assert!(matches!(read.2, Err(Error::NotFound { .. })));
}
