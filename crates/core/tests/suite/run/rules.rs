//! Each rule of §4.3, §4.5 and §4.6 on a one-project workspace.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use urepo_core::key::Key;
use urepo_core::model::TaskAddress;
use urepo_core::run::{
    Confirmation, FailurePolicy, Reason, RunOutcome, StoreUse, TaskRunRequest, TaskState,
};
use urepo_core::store::LocalStore;
use urepo_sys::sim;

use crate::support::cloud::{self, Recorder};
use crate::support::loaded::Loaded;
use crate::support::process::{self, Started};
use crate::support::world;

fn options() -> TaskRunRequest {
    TaskRunRequest::default()
}

fn started(list: &Arc<Mutex<Vec<Started>>>) -> Vec<Started> {
    list.lock().expect("the fixture is valid").clone()
}

#[test]
fn a_task_sees_exactly_the_variables_of_section_4_3() {
    let (mut world, list) = cloud::app(
        1,
        r#"
[task.check]
run     = "fake check"
pass    = ["MODE", "UNSET"]
secrets = ["TOKEN"]
cpus    = 2
"#,
    );
    for (name, value) in [
        ("HOME", "/home/user"),
        ("TMPDIR", "/tmp/user"),
        ("LANG", "C.UTF-8"),
        ("TERM", "xterm"),
        ("PATH", "/opt/personal/bin:/usr/bin"),
        ("MODE", "fast"),
        ("TOKEN", "hunter2"),
        ("UNRELATED", "never"),
    ] {
        world.set_variable(name, value);
    }
    cloud::run(&mut world, "check", &options());
    let seen = &started(&list)[0].variables;
    let expected: BTreeMap<String, String> = [
        (
            "PATH",
            "/home/user/.cargo/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
        ),
        ("HOME", "/home/user"),
        ("TMPDIR", "/tmp/user"),
        ("LANG", "C.UTF-8"),
        ("TERM", "xterm"),
        ("UREPO_CPUS", "2"),
        ("UREPO_ROOT", "/work"),
        ("SHARED", "workspace"),
        ("OWN", "project"),
        ("MODE", "fast"),
        ("TOKEN", "hunter2"),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .collect();
    assert_eq!(*seen, expected);
}

#[test]
fn the_project_env_table_replaces_the_workspace_one() {
    let (mut world, list) = cloud::app(2, "[task.check]\nrun = \"fake check\"\n");
    world::write(
        &mut world,
        &[(
            "app/urepo.toml",
            "[project]\nname = \"app\"\n\n[env]\nSHARED = \"project\"\n\n[task.check]\nrun = \"fake check\"\n",
        )],
    );
    cloud::run(&mut world, "check", &options());
    assert_eq!(started(&list)[0].variables["SHARED"], "project");
}

#[test]
fn a_secret_is_masked_and_keeps_the_result_local() {
    let (mut world, _) = cloud::app(
        3,
        r#"
[task.leak]
run     = "fake leak echo=TOKEN"
secrets = ["TOKEN"]

[task.fails]
run     = "fake fails echo=TOKEN fail"
secrets = ["TOKEN"]
"#,
    );
    world.set_variable("TOKEN", "hunter2");
    let recorder = Recorder::default();
    let leak = cloud::observed(&mut world, "leak", &options(), &recorder);
    let fails = cloud::observed(&mut world, "fails", &options(), &recorder);
    let output = String::from_utf8(recorder.output.lock().unwrap().clone()).unwrap();
    assert!(
        output.contains("***") && !output.contains("hunter2"),
        "{output}"
    );
    let tail = cloud::report(&fails, "app:fails").output.clone().unwrap();
    assert!(tail.contains("***") && !tail.contains("hunter2"), "{tail}");
    let report = cloud::report(&leak, "app:leak");
    assert!(report.local);
    let key = report.key.unwrap();
    let record = cloud::record(world.files(), &key).expect("the success is recorded locally");
    let log = world
        .run(async |sys| LocalStore::open(sys).unwrap().log(&record.log).await)
        .finished()
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(log, b"ran leak\n***\n");
}

#[test]
fn a_secret_enters_the_key_by_name_and_pass_by_value() {
    let (mut world, _) = cloud::app(
        4,
        r#"
[task.secret]
run     = "fake secret"
secrets = ["TOKEN"]

[task.passed]
run  = "fake passed"
pass = ["MODE"]
"#,
    );
    world.set_variable("TOKEN", "one");
    world.set_variable("MODE", "one");
    cloud::run(&mut world, "secret", &options());
    cloud::run(&mut world, "passed", &options());
    world.set_variable("TOKEN", "two");
    world.set_variable("MODE", "two");
    let secret = cloud::run(&mut world, "secret", &options());
    let passed = cloud::run(&mut world, "passed", &options());
    assert_eq!(secret.tasks[0].state, TaskState::Current);
    assert_eq!(passed.tasks[0].state, TaskState::Ran);
}

#[test]
fn arguments_after_the_separator_make_an_unrecorded_partial_run() {
    let (mut world, list) = cloud::app(
        5,
        r#"
[task.build]
run     = "fake build in=data.txt out=out/build.txt"
outputs = ["out/build.txt"]

[task.test]
run   = "fake test"
after = ["build"]
"#,
    );
    let partial = TaskRunRequest {
        arguments: vec!["-k".to_owned(), "it's".to_owned()],
        ..options()
    };
    let first = cloud::run(&mut world, "test", &partial);
    assert!(first.partial);
    assert_eq!(cloud::report(&first, "app:test").reason, Reason::Partial);
    assert_eq!(started(&list)[1].script, r"fake test '-k' 'it'\''s'");
    let again = cloud::run(&mut world, "test", &partial);
    assert_eq!(cloud::states(&again)["app:build"], TaskState::Current);
    assert_eq!(cloud::states(&again)["app:test"], TaskState::Ran);
    let whole = cloud::run(&mut world, "test", &options());
    assert_eq!(cloud::states(&whole)["app:test"], TaskState::Ran);
    assert_eq!(cloud::records(world.files()).len(), 2);
}

#[test]
fn an_uncached_task_always_runs_and_is_never_recorded() {
    let (mut world, _) = cloud::app(
        6,
        r#"
[task.seed]
run   = "fake seed"
cache = false

[task.after-seed]
run    = "fake after-seed"
after  = ["seed"]
inputs = []
"#,
    );
    cloud::run(&mut world, "after-seed", &options());
    let second = cloud::run(&mut world, "after-seed", &options());
    assert_eq!(cloud::states(&second)["app:seed"], TaskState::Ran);
    assert_eq!(cloud::report(&second, "app:seed").reason, Reason::Uncached);
    assert_eq!(
        cloud::states(&second)["app:after-seed"],
        TaskState::Current,
        "an uncached task without outputs only orders its successor"
    );
    let records = cloud::records(world.files());
    assert!(
        records
            .iter()
            .all(|record| record.task.to_string() != "app:seed")
    );
}

#[test]
fn the_outputs_of_an_uncached_task_enter_its_successors_key() {
    let (mut world, _) = cloud::app(
        7,
        r#"
[task.generate]
run     = "fake generate in=data.txt out=out/generated.txt"
cache   = false
outputs = ["out/generated.txt"]

[task.use]
run    = "fake use"
after  = ["generate"]
inputs = []
"#,
    );
    cloud::run(&mut world, "use", &options());
    let unchanged = cloud::run(&mut world, "use", &options());
    assert_eq!(cloud::states(&unchanged)["app:use"], TaskState::Current);
    world::write(&mut world, &[("app/data.txt", "other\n")]);
    let changed = cloud::run(&mut world, "use", &options());
    assert_eq!(cloud::states(&changed)["app:use"], TaskState::Ran);
}

const CONFIRM: &str = r#"
[task.wipe]
run     = "fake wipe"
cache   = false
confirm = "Deletes everything"
"#;

#[test]
fn a_confirmation_without_a_terminal_fails_the_task() {
    let (mut world, list) = cloud::app(8, CONFIRM);
    let view = cloud::run(&mut world, "wipe", &options());
    assert_eq!(view.tasks[0].state, TaskState::Failed);
    assert_eq!(view.tasks[0].reason, Reason::NoTerminal);
    assert_eq!(view.outcome, RunOutcome::Failed);
    assert!(started(&list).is_empty());
}

#[test]
fn yes_answers_a_confirmation_without_a_terminal() {
    let (mut world, _) = cloud::app(9, CONFIRM);
    let given = TaskRunRequest {
        confirmation: Confirmation::Given,
        ..options()
    };
    let view = cloud::run(&mut world, "wipe", &given);
    assert_eq!(view.tasks[0].state, TaskState::Ran);
}

#[test]
fn a_person_confirms_on_the_terminal_with_yes_and_only_yes() {
    let (mut world, _) = cloud::app(10, CONFIRM);
    world.attach_terminal(["yes", "no"]);
    let recorder = Recorder::default();
    let first = cloud::observed(&mut world, "wipe", &options(), &recorder);
    let second = cloud::observed(&mut world, "wipe", &options(), &recorder);
    assert_eq!(first.tasks[0].state, TaskState::Ran);
    assert_eq!(second.tasks[0].reason, Reason::NotConfirmed);
    assert_eq!(
        *recorder.confirmed.lock().unwrap(),
        ["Deletes everything", "Deletes everything"]
    );
}

const FAILING: &str = r#"
[task.broken]
run = "fake broken fail ms=10"

[task.after-broken]
run   = "fake after-broken"
after = ["broken"]

[task.slow]
run = "fake slow ms=1000"

[task.after-slow]
run   = "fake after-slow"
after = ["slow"]

[task.all]
run   = "fake all"
after = ["after-broken", "after-slow"]
"#;

#[test]
fn a_failure_blocks_what_waits_for_it_and_the_rest_continue() {
    let (mut world, _) = cloud::app(11, FAILING);
    let view = cloud::run(&mut world, "all", &options());
    let states = cloud::states(&view);
    assert_eq!(states["app:broken"], TaskState::Failed);
    assert_eq!(
        cloud::report(&view, "app:broken").reason,
        Reason::Exited { status: Some(1) }
    );
    assert_eq!(states["app:after-slow"], TaskState::Ran);
    let by: TaskAddress = "app:broken".parse().unwrap();
    for task in ["app:after-broken", "app:all"] {
        assert_eq!(
            cloud::report(&view, task).reason,
            Reason::Blocked { by: by.clone() },
            "{task}"
        );
    }
    assert_eq!(view.outcome, RunOutcome::Failed);
}

#[test]
fn a_failure_is_kept_here_and_never_satisfies_a_lookup() {
    let (mut world, list) = cloud::app(12, FAILING);
    let first = cloud::run(&mut world, "broken", &options());
    let key = first.tasks[0].key.unwrap();
    let failure = world
        .run(async |sys| LocalStore::open(sys).unwrap().failure(&key).await)
        .finished()
        .unwrap()
        .unwrap()
        .expect("the failure is kept");
    assert_eq!(failure.status, Some(1));
    assert!(cloud::record(world.files(), &key).is_none());
    let second = cloud::run(&mut world, "broken", &options());
    assert_eq!(second.tasks[0].state, TaskState::Failed);
    assert_eq!(started(&list).len(), 2);
}

#[test]
fn fail_fast_stops_the_run_at_the_first_failure() {
    let (mut world, _) = cloud::app(13, FAILING);
    let fast = TaskRunRequest {
        failure: FailurePolicy::Stop,
        ..options()
    };
    let view = cloud::run(&mut world, "all", &fast);
    let by: TaskAddress = "app:broken".parse().unwrap();
    assert_eq!(cloud::states(&view)["app:broken"], TaskState::Failed);
    for task in ["app:slow", "app:after-slow", "app:all"] {
        let report = cloud::report(&view, task);
        assert_eq!(report.state, TaskState::Blocked, "{task}");
        assert_eq!(report.reason, Reason::Stopped { by: by.clone() }, "{task}");
    }
    assert!(cloud::records(world.files()).is_empty());
}

#[test]
fn all_ignores_the_store_and_still_records() {
    let (mut world, _) = cloud::app(14, "[task.check]\nrun = \"fake check\"\n");
    cloud::run(&mut world, "check", &options());
    let all = TaskRunRequest {
        store: StoreUse::Ignore,
        ..options()
    };
    let view = cloud::run(&mut world, "check", &all);
    assert_eq!(view.tasks[0].state, TaskState::Ran);
    assert_eq!(view.tasks[0].reason, Reason::StoreIgnored);
    assert_eq!(cloud::records(world.files()).len(), 1);
}

/// The processors each task of [`PARALLEL`] asks for, how long it lasts,
/// and whether it runs alone.
const SHAPES: [(&str, usize, u64, bool); 7] = [
    ("two-a", 2, 300, false),
    ("two-b", 2, 200, false),
    ("three", 3, 250, false),
    ("one-a", 1, 100, false),
    ("one-b", 1, 400, false),
    ("alone", 4, 150, true),
    ("huge", 4, 120, false),
];

const PARALLEL: &str = r#"
[task.two-a]
run  = "fake two-a ms=300"
cpus = 2

[task.two-b]
run  = "fake two-b ms=200"
cpus = 2

[task.three]
run  = "fake three ms=250"
cpus = 3

[task.one-a]
run = "fake one-a ms=100"

[task.one-b]
run = "fake one-b ms=400"

[task.alone]
run       = "fake alone ms=150"
exclusive = true

[task.huge]
run  = "fake huge ms=120"
cpus = 16

[task.all]
run   = "fake all ms=1"
after = ["two-a", "two-b", "three", "one-a", "one-b", "alone", "huge"]
"#;

/// Over many seeds, the processes running at any time never ask for more
/// than the machine's four processors, an exclusive task runs alone, and
/// each task sees the number it was granted.
#[test]
fn processors_are_never_over_committed_and_exclusive_runs_alone() {
    for seed in sim::seeds() {
        let (mut world, list) = cloud::app(seed, PARALLEL);
        world.set_processors(4);
        cloud::run(&mut world, "all", &options());
        let intervals: Vec<(&str, Duration, Duration, usize, bool)> = world
            .trace()
            .steps()
            .iter()
            .filter(|step| step.text.starts_with("spawn sh "))
            .filter_map(|step| {
                let (label, cpus, milliseconds, alone) = SHAPES
                    .iter()
                    .find(|shape| step.text.contains(&format!("fake {} ", shape.0)))?;
                let end = step.time + Duration::from_millis(*milliseconds);
                Some((*label, step.time, end, *cpus, *alone))
            })
            .collect();
        assert_eq!(intervals.len(), SHAPES.len(), "seed {seed}");
        for (label, start, _, _, alone) in &intervals {
            let overlapping: Vec<_> = intervals
                .iter()
                .filter(|other| other.1 <= *start && *start < other.2)
                .collect();
            let used: usize = overlapping.iter().map(|other| other.3).sum();
            assert!(
                used <= 4,
                "seed {seed}: {used} processors at the start of {label}"
            );
            if *alone {
                assert_eq!(overlapping.len(), 1, "seed {seed}: {label} ran with others");
            }
        }
        let granted: BTreeMap<String, String> = started(&list)
            .into_iter()
            .map(|started| {
                let label = started.script.split_whitespace().nth(1).unwrap().to_owned();
                (label, started.variables["UREPO_CPUS"].clone())
            })
            .collect();
        assert_eq!(granted["huge"], "4");
        assert_eq!(granted["alone"], "4");
        assert_eq!(granted["three"], "3");
        assert_eq!(granted["one-a"], "1");
    }
}

#[test]
fn a_record_is_made_on_success_with_its_fields() {
    let (mut world, _) = cloud::app(15, "[task.check]\nrun = \"fake check ms=1500\"\n");
    world.set_processors(8);
    let view = cloud::run(&mut world, "check", &options());
    let record = cloud::record(world.files(), &view.tasks[0].key.unwrap()).unwrap();
    assert_eq!(record.task.to_string(), "app:check");
    assert_eq!(record.runner, "linux-x86_64-8cpu");
    assert_eq!(record.seconds, Duration::from_millis(1500));
    assert_eq!(view.tasks[0].milliseconds, Some(1500));
}

#[test]
fn a_local_zero_output_predecessor_orders_without_changing_downstream_key() {
    let first_toml = "\
[task.install]
run   = \"fake install-v1\"
local = true

[task.build]
run    = \"fake build\"
inputs = []
after  = [\"install\"]
";
    let second_toml = "\
[task.install]
run   = \"fake install-v2\"
local = true

[task.build]
run    = \"fake build\"
inputs = []
after  = [\"install\"]
";
    let (mut one, _) = cloud::app(16, first_toml);
    let view_one = cloud::run(&mut one, "build", &options());
    let key_one = cloud::report(&view_one, "app:build").key.unwrap();

    let (mut two, _) = cloud::app(17, second_toml);
    let view_two = cloud::run(&mut two, "build", &options());
    let key_two = cloud::report(&view_two, "app:build").key.unwrap();

    assert_eq!(
        key_one, key_two,
        "a local zero-output task orders execution without entering the downstream key"
    );
}

#[test]
fn a_missing_on_disk_path_reruns_a_cached_local_task() {
    use urepo_core::config::TaskTable;
    use urepo_core::extension::{
        DiscoverAnswer, DiscoverRequest, DiscoveredProject, Extension, InputsAnswer, InputsRequest,
        MessageVersion, Reply, TasksAnswer, TasksRequest,
    };
    use urepo_core::model::ExtensionName;

    use crate::support::loaded::Loaded;
    use crate::support::process;
    use crate::support::world::{self, ROOT};

    struct LocalInstall {
        name: ExtensionName,
    }

    impl Extension for LocalInstall {
        fn name(&self) -> &ExtensionName {
            &self.name
        }

        fn schema(&self) -> u32 {
            1
        }

        fn discover<'call>(
            &'call self,
            _: &'call dyn urepo_sys::Sys,
            _: &'call DiscoverRequest,
        ) -> Reply<'call, DiscoverAnswer> {
            Box::pin(async {
                Ok(Some(DiscoverAnswer {
                    v: MessageVersion,
                    read: Vec::new(),
                    projects: vec![DiscoveredProject {
                        path: "app".to_owned(),
                        depends: Vec::new(),
                        after: Vec::new(),
                    }],
                }))
            })
        }

        fn tasks<'call>(
            &'call self,
            _: &'call dyn urepo_sys::Sys,
            _: &'call TasksRequest,
        ) -> Reply<'call, TasksAnswer> {
            let install = TaskTable {
                run: vec!["fake install out=node_modules/stamp".to_owned()],
                inputs: Some(Vec::new()),
                outputs: Some(Vec::new()),
                cache: Some(true),
                local: Some(true),
                ..TaskTable::default()
            };
            Box::pin(async move {
                Ok(Some(TasksAnswer {
                    v: MessageVersion,
                    tasks: BTreeMap::from([("install".parse().unwrap(), install)]),
                }))
            })
        }

        fn inputs<'call>(
            &'call self,
            _: &'call dyn urepo_sys::Sys,
            _: &'call InputsRequest,
        ) -> Reply<'call, InputsAnswer> {
            Box::pin(async {
                Ok(Some(InputsAnswer {
                    v: MessageVersion,
                    files: Vec::new(),
                    values: BTreeMap::new(),
                    present: vec!["app/node_modules".to_owned()],
                }))
            })
        }
    }

    use urepo_sys::sim::World;

    let mut world = World::new(18);
    world::write(
        &mut world,
        &[(
            ".urepo/urepo.toml",
            "[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\nextensions = [\"inst\"]\n",
        )],
    );
    process::serve(&mut world);

    let run_install = |world: &mut World| {
        let recorder = Recorder::default();
        world
            .run(async |sys| {
                let ext = LocalInstall {
                    name: "inst".parse().unwrap(),
                };
                let loaded = Loaded::new(sys, vec![Box::new(ext)]).await?;
                let store = loaded.store(sys)?;
                let target = loaded
                    .graph
                    .select_tasks("install", None, Path::new(ROOT))?;
                loaded
                    .scheduler(&store)
                    .run(sys, &target, &options(), &recorder)
                    .await
            })
            .finished()
            .unwrap()
            .unwrap()
    };

    // Cold run executes and creates `app/node_modules`.
    let first = run_install(&mut world);
    assert_eq!(first.tasks[0].state, TaskState::Ran);
    assert_eq!(first.tasks[0].reason, Reason::Unrecorded);

    // Warm run hits the local store because `app/node_modules` exists on disk.
    let second = run_install(&mut world);
    assert_eq!(second.tasks[0].state, TaskState::Current);
    assert_eq!(second.tasks[0].reason, Reason::Recorded);

    // Deleting `app/node_modules` makes the recorded task stale with `Reason::Missing`.
    world
        .files_mut()
        .remove(Path::new(ROOT).join("app/node_modules"));
    let third = run_install(&mut world);
    assert_eq!(third.tasks[0].state, TaskState::Ran);
    assert_eq!(
        third.tasks[0].reason,
        Reason::Missing {
            path: "app/node_modules".to_owned()
        }
    );
}

/// The key and the `UREPO_ROOT` of `app:check` in a workspace whose root is
/// `root`.
fn checked_at(root: &str) -> (Option<Key>, String) {
    let mut world = sim::World::new(7);
    for (path, text) in [
        (".urepo/urepo.toml", cloud::ROOT_FILE),
        (
            "app/urepo.toml",
            "[project]\nname = \"app\"\n\n[task.check]\nrun = \"fake check\"\n",
        ),
        ("app/data.txt", "data\n"),
    ] {
        world.files_mut().write(Path::new(root).join(path), text);
    }
    let list = Arc::default();
    process::serve_into(&mut world, Arc::clone(&list));
    let view = world::finished(world.run(async |sys| {
        let loaded = Loaded::at(sys, Path::new(root), Vec::new()).await?;
        let store = loaded.store(sys)?;
        loaded
            .scheduler(&store)
            .task_run(
                sys,
                "check",
                None,
                Path::new(root),
                &options(),
                &Recorder::default(),
            )
            .await
    }));
    let seen = started(&list)[0].variables["UREPO_ROOT"].clone();
    (cloud::report(&view, "app:check").key, seen)
}

#[test]
fn urepo_root_is_the_workspace_root_and_no_part_of_the_key() {
    let (here, here_root) = checked_at("/work");
    let (moved, moved_root) = checked_at("/home/ann/worktrees/feature");
    assert_eq!(here_root, "/work");
    assert_eq!(moved_root, "/home/ann/worktrees/feature");
    assert!(here.is_some());
    assert_eq!(here, moved);
}

#[test]
fn ambient_variables_reach_the_task_and_stay_out_of_its_key() {
    let (mut world, list) = cloud::app(
        9,
        "[task.check]\nrun     = \"fake check\"\nambient = [\"CI\"]\n",
    );
    let root = format!("ambient = [\"DOCKER_HOST\"]\n\n{}", cloud::ROOT_FILE);
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", &root),
            (
                "app/urepo.toml",
                "ambient = [\"TEST_MAX_WORKERS\"]\n\n[project]\nname = \"app\"\n\n\
                 [task.check]\nrun     = \"fake check\"\nambient = [\"CI\"]\n",
            ),
        ],
    );
    let values = [
        ("CI", "true"),
        ("DOCKER_HOST", "unix:///a"),
        ("TEST_MAX_WORKERS", "4"),
    ];
    for (name, value) in values {
        world.set_variable(name, value);
    }
    let first = cloud::run(&mut world, "check", &options());
    let seen = &started(&list)[0].variables;
    for (name, value) in values {
        assert_eq!(seen.get(name).map(String::as_str), Some(value), "{name}");
    }
    for (name, value) in [
        ("CI", "1"),
        ("DOCKER_HOST", "unix:///b"),
        ("TEST_MAX_WORKERS", "8"),
    ] {
        world.set_variable(name, value);
    }
    let second = cloud::run(&mut world, "check", &options());
    assert_eq!(
        cloud::report(&second, "app:check").key,
        cloud::report(&first, "app:check").key
    );
    assert_eq!(
        cloud::report(&second, "app:check").state,
        TaskState::Current
    );
    assert_eq!(started(&list).len(), 1, "the second run reuses the record");
    assert!(!cloud::report(&first, "app:check").local);
}
