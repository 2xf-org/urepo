//! Runs of the projects of one workspace in one process, of shards in CI
//! jobs, of twin projects, of a plan beside its run, and of one cache on two
//! machines.

use urepo_api::{Pinned, Together};

use super::*;

/// The pinned tool `uv` at `version`, installed below `home`, as the tools
/// of one machine give it: its folder is of the machine, its name, version,
/// and checksum are not.
struct Machine {
    home: &'static str,
    version: Mutex<String>,
}

impl Machine {
    fn new(home: &'static str) -> Self {
        Self {
            home,
            version: Mutex::new("0.10.9".to_owned()),
        }
    }
}

impl Tools for Machine {
    fn planned<'a>(
        &'a self,
        project: &'a Project,
        task: &'a Task,
    ) -> BoxFuture<'a, Result<Programs, ExtensionError>> {
        self.programs(project, task)
    }

    fn programs<'a>(
        &'a self,
        _: &'a Project,
        task: &'a Task,
    ) -> BoxFuture<'a, Result<Programs, ExtensionError>> {
        let version = self.version.lock().unwrap().clone();
        let programs = if task.tools.iter().any(|tool| tool == "uv") {
            Programs {
                path: vec![PathBuf::from(format!(
                    "{}/tools/uv-{version}/bin",
                    self.home
                ))],
                pinned: vec![Pinned {
                    name: "uv".to_owned(),
                    program: format!("sha-{version}"),
                    version,
                }],
                shell: String::new(),
            }
        } else {
            Programs::default()
        };
        Box::pin(async move { Ok(programs) })
    }
}

/// Runs `selected` of `setup` with `options` and the tools of `machine`,
/// with the cache in `/cache` that every machine shares.
fn run_on(
    world: &mut World,
    setup: &Setup,
    machine: &Machine,
    selected: &[&str],
    options: &Options,
) -> Vec<String> {
    let selected: Vec<TaskName> = selected.iter().map(|name| name.parse().unwrap()).collect();
    let finished = world
        .run(async |sys| {
            let root = Path::new("/repo");
            let keys = Reader::new(
                sys,
                root,
                &setup.config,
                &setup.projects,
                &setup.tracked,
                machine,
            );
            let results = Cache::new(sys, PathBuf::from("/cache"), root);
            let history = Listed { sys, given: &[] };
            let parts = Parts {
                keys: &keys,
                results: &results,
                tools: machine,
                ports: &NoPorts,
                history: &history,
                languages: &[],
            };
            let runner = Runner::new(
                sys,
                root,
                Path::new(HOME),
                &setup.config,
                &setup.projects,
                &setup.tracked,
                parts,
            );
            runner.run(&selected, options).await.unwrap()
        })
        .finished()
        .unwrap();
    finished.iter().map(row).collect()
}

/// What a plan of `selected` with `options` shows, as `task state reason`.
fn plan(world: &mut World, setup: &Setup, selected: &[&str], options: &Options) -> Vec<String> {
    let selected: Vec<TaskName> = selected.iter().map(|name| name.parse().unwrap()).collect();
    let planned = world
        .run(async |sys| {
            with_runner(
                sys,
                &setup.config,
                &setup.projects,
                &[],
                &setup.tracked,
                async |runner| runner.plan(&selected, options).await.unwrap(),
            )
            .await
        })
        .finished()
        .unwrap();
    planned
        .iter()
        .map(|planned| {
            let shown = match planned.shard {
                Some(shard) => format!("{} {shard}", planned.task),
                None => planned.task.to_string(),
            };
            match &planned.reason {
                Some(reason) => format!("{shown} would run {reason}"),
                None => format!("{shown} cached"),
            }
        })
        .collect()
}

/// The crate `name` of the workspace `ws`, which needs `needs`, with a
/// `test` that one `cargo test` runs for several crates, and that the
/// output names when it fails.
fn crate_of(name: &str, needs: &[&str]) -> Project {
    let mut test = task("test", &format!("cargo test -p {name}"), &["^test"], &[]);
    test.together = Some(Together {
        run: vec!["cargo test {each}".to_owned()],
        each: format!("-p {name}"),
        failed: Some(format!("`-p {name} ")),
    });
    let mut found = project(name, needs, vec![test]);
    found.path = format!("ws/{name}");
    found.lang = "rust".to_owned();
    found.workspace = own_workspace("ws");
    found
}

/// A world where `cargo test` fails for each crate whose folder holds
/// `FAIL`, and names it in its last lines as Cargo does, unless `NAMES` is
/// gone from `ws`.
fn cargo(world: &mut World) -> Arc<Mutex<Vec<String>>> {
    world.files_mut().write("/repo/ws/NAMES", "1");
    for name in ["a", "b", "c"] {
        world
            .files_mut()
            .write(format!("/repo/ws/{name}/lib.rs"), "fn f() {}");
    }
    let started: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&started);
    world.process(move |invocation| {
        let script = invocation.script()?.to_owned();
        seen.lock().unwrap().push(script.clone());
        let failed: Vec<&str> = ["a", "b", "c"]
            .into_iter()
            .filter(|name| script.contains(&format!("-p {name}")))
            .filter(|name| invocation.read(format!("{name}/FAIL")).is_some())
            .collect();
        if failed.is_empty() {
            return Some(Behaviour::exit(0));
        }
        let mut output = format!("error: {} targets failed:\n", failed.len());
        if invocation.read("NAMES").is_some() {
            for name in failed {
                output.push_str(&format!("    `-p {name} --lib`\n"));
            }
        }
        Some(Behaviour::exit(101).stdout(output))
    });
    started
}

/// KEYS2-6: in one process for several crates, a crate that the output
/// names is `failed`, the others `ran` and keep their result, and a crate
/// that waits for a failed one is `skipped`. When the output names none,
/// every crate fails, and none keeps a result.
#[test]
fn one_process_for_several_projects_fails_only_the_projects_that_failed() {
    sim::check(|world| {
        let started = cargo(world);
        world.files_mut().write("/repo/ws/b/FAIL", "1");
        let setup = Setup::of(vec![
            crate_of("a", &["b"]),
            crate_of("b", &[]),
            crate_of("c", &[]),
        ]);
        let all = ["a:test", "b:test", "c:test"];
        assert_eq!(
            setup.go(world, &all),
            [
                "b:test failed (error: 1 targets failed:\n    `-p b --lib`) first run",
                "a:test skipped for b:test",
                "c:test ran first run",
            ]
        );
        assert_eq!(started.lock().unwrap().len(), 1, "one process");
        let rows = setup.go(world, &all);
        assert!(rows.contains(&"c:test cached".to_owned()), "{rows:?}");
        world.files_mut().remove("/repo/ws/b/FAIL");
        world.files_mut().write("/repo/ws/c/FAIL", "1");
        world.files_mut().remove("/repo/ws/NAMES");
        world.files_mut().write("/repo/ws/a/lib.rs", "fn g() {}");
        let rows = setup.go(world, &all);
        assert!(
            rows.iter()
                .filter(|row| row.starts_with("b:test") || row.starts_with("c:test"))
                .all(|row| row.contains("failed")),
            "the output names no crate, so each crate of the process fails: {rows:?}"
        );
        world.files_mut().remove("/repo/ws/c/FAIL");
        let rows = setup.go(world, &all);
        assert!(
            rows.iter().all(|row| row.contains(" ran ")),
            "a failed process keeps nothing: {rows:?}"
        );
    });
}

/// KEYS2-8: a task in one process with a task that it waits for is keyed
/// as it would be alone, so the plan and the run agree.
#[test]
fn a_task_in_one_process_is_keyed_with_the_tasks_that_it_waits_for() {
    sim::check(|world| {
        cargo(world);
        let setup = Setup::of(vec![crate_of("a", &["b"]), crate_of("b", &[])]);
        let both = ["a:test", "b:test"];
        setup.go(world, &both);
        assert_eq!(
            plan(world, &setup, &both, &Options::default()),
            ["a:test cached", "b:test cached"]
        );
        assert_eq!(setup.go(world, &both), ["a:test cached", "b:test cached"]);
        world.files_mut().write("/repo/ws/b/lib.rs", "fn h() {}");
        assert_eq!(
            plan(world, &setup, &both, &Options::default()),
            [
                "b:test would run lib.rs changed",
                "a:test would run needs b"
            ]
        );
        assert_eq!(
            setup.go(world, &both),
            ["b:test ran lib.rs changed", "a:test ran needs b"]
        );
    });
}

/// KEYS2-7: `--dry-run` shows what the same run would do with `--all` and
/// with the words after `--`.
#[test]
fn a_plan_reads_all_and_the_words_after_two_dashes() {
    sim::check(|world| {
        prepare(world);
        let setup = Setup::of(projects("pass"));
        setup.go(world, &["a:test"]);
        let all = Options {
            all: true,
            ..Options::default()
        };
        assert_eq!(
            plan(world, &setup, &["a:test"], &all),
            ["d:test would run --all", "a:test would run --all"]
        );
        let passed = Options {
            passed: vec!["-k".to_owned(), "zzz".to_owned()],
            ..Options::default()
        };
        assert_eq!(
            plan(world, &setup, &["a:test"], &passed),
            ["a:test would run command changed", "d:test cached"]
        );
        assert_eq!(
            setup.run(world, &["a:test"], &passed),
            ["a:test ran command changed", "d:test cached"]
        );
    });
}

/// KEYS2-5: two projects with the same files and the same command never
/// share a result.
#[test]
fn twin_projects_never_share_a_result() {
    sim::check(|world| {
        let started = prepare(world);
        let twin = |name: &str| {
            let mut found = project(name, &[], vec![task("test", "pass", &[], &[])]);
            found.path = format!("p/{name}");
            found.workspace = own_workspace("p");
            found
        };
        for name in ["x", "y"] {
            world
                .files_mut()
                .write(format!("/repo/p/{name}/package.json"), "{}");
        }
        let setup = Setup::of(vec![twin("x"), twin("y")]);
        assert_eq!(setup.go(world, &["x:test"]), ["x:test ran first run"]);
        assert_eq!(setup.go(world, &["y:test"]), ["y:test ran first run"]);
        assert_eq!(
            *started.lock().unwrap(),
            ["pass in /repo/p/x", "pass in /repo/p/y"]
        );
    });
}

/// KEYS2-15 and KEYS2-17: in a CI job of one shard, each shard of a task
/// that the named task waits for runs first, and each shard says why it
/// runs from its own last run.
#[test]
fn a_shard_waits_for_every_shard_of_what_it_waits_for() {
    sim::check(|world| {
        world.process(|invocation| {
            let shard = invocation.variable("UREPO_SHARD").unwrap_or_default();
            let fails = invocation
                .read("FAIL")
                .is_some_and(|text| text == shard.as_bytes());
            Some(Behaviour::exit(i32::from(fails)))
        });
        let sharded = |name: &str, needs: &[&str]| {
            let mut test = task("test", "pass", &["^test"], &[]);
            test.shards = 2;
            project(name, needs, vec![test])
        };
        world.files_mut().write("/repo/d/FAIL", "2/2");
        let setup = Setup::of(vec![sharded("a", &["d"]), sharded("d", &[])]);
        world.set_variable("UREPO_SHARD", "1/2");
        assert_eq!(
            setup.go(world, &["a:test"]),
            [
                "d:test 1/2 ran first run",
                "d:test 2/2 failed (`pass` exited with status 1) first run",
                "a:test 1/2 skipped for d:test",
            ]
        );
        world.set_variable("UREPO_SHARD", "");
        world.files_mut().remove("/repo/d/FAIL");
        setup.go(world, &["a:test"]);
        world.files_mut().write("/repo/a/x.py", "2");
        assert_eq!(
            setup.go(world, &["a:test"]),
            [
                "a:test 1/2 ran x.py changed",
                "a:test 2/2 ran x.py changed",
                "d:test 1/2 cached",
                "d:test 2/2 cached",
            ]
        );
    });
}

/// KEYS2-14: a result made on one machine is `cached` on another with the
/// same files, tools, and platform, though its home, its `PATH`, and the
/// folders of its tools differ.
#[test]
fn a_result_of_one_machine_is_cached_on_another() {
    sim::check(|world| {
        prepare(world);
        let mut projects = projects("pass");
        for project in &mut projects {
            for task in &mut project.tasks {
                task.tools = vec!["uv".to_owned()];
            }
        }
        let setup = Setup::of(projects);
        world.set_variable("HOME", "/home/runner");
        world.set_variable("PATH", "/opt/hostedtoolcache/bin:/usr/bin:/bin");
        let ci = Machine::new("/home/runner/.urepo");
        assert_eq!(
            run_on(world, &setup, &ci, &["a:test"], &Options::default()),
            ["d:test ran first run", "a:test ran first run"]
        );
        world.set_variable("HOME", "/Users/mara");
        world.set_variable("PATH", "/Users/mara/.urepo/bin:/opt/homebrew/bin:/usr/bin");
        let laptop = Machine::new("/Users/mara/.urepo");
        assert_eq!(
            run_on(world, &setup, &laptop, &["a:test"], &Options::default()),
            ["a:test cached", "d:test cached"]
        );
        *laptop.version.lock().unwrap() = "0.10.10".to_owned();
        assert_eq!(
            run_on(world, &setup, &laptop, &["a:test"], &Options::default()),
            [
                "d:test ran uv 0.10.10 is new",
                "a:test ran uv 0.10.10 is new"
            ]
        );
    });
}

/// KEYS2-9: the install of a workspace runs with the pinned tools of its
/// project first on its `PATH`, and runs again for a new version of one.
#[test]
fn the_install_runs_with_the_pinned_tools_and_again_for_a_new_version() {
    sim::check(|world| {
        let paths: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen = Arc::clone(&paths);
        world.process(move |invocation| {
            if invocation.script()? == "sync" {
                seen.lock()
                    .unwrap()
                    .push(invocation.variable("PATH").unwrap_or_default().to_owned());
            }
            Some(Behaviour::exit(0))
        });
        world.files_mut().write("/repo/a/app.py", "1");
        let mut a = project("a", &[], vec![task("test", "pass", &[], &[])]);
        a.tasks[0].tools = vec!["uv".to_owned()];
        a.workspace.install = Some("sync".to_owned());
        let setup = Setup::of(vec![a]);
        let machine = Machine::new("/home/mara/.urepo");
        run_on(world, &setup, &machine, &["a:test"], &Options::default());
        run_on(world, &setup, &machine, &["a:test"], &Options::default());
        *machine.version.lock().unwrap() = "0.10.10".to_owned();
        run_on(world, &setup, &machine, &["a:test"], &Options::default());
        let paths = paths.lock().unwrap();
        assert_eq!(paths.len(), 2, "{paths:?}");
        assert!(paths[0].starts_with("/home/mara/.urepo/tools/uv-0.10.9/bin"));
        assert!(paths[1].starts_with("/home/mara/.urepo/tools/uv-0.10.10/bin"));
    });
}

/// KEYS2-11: an entry of `inputs` is a path from the folder of the project,
/// a path from the root with a leading `/`, or a pattern with `*` and `**`,
/// and `!` leaves out what it names. An entry outside the repository, or a
/// path that names nothing, fails the task with the line of the file.
#[test]
fn inputs_are_paths_from_the_project_or_the_root_or_patterns() {
    sim::check(|world| {
        prepare(world);
        for (file, text) in [
            ("a/fixtures/f.txt", "1"),
            ("a/fixtures/big/b.txt", "1"),
            ("config/shared.cfg", "1"),
        ] {
            world.files_mut().write(format!("/repo/{file}"), text);
        }
        let mut test = task("test", "pass", &[], &[]);
        test.inputs = vec![
            "fixtures/**".to_owned(),
            "!fixtures/big/**".to_owned(),
            "/config".to_owned(),
        ];
        let mut setup = Setup::of(vec![project("a", &[], vec![test])]);
        setup.go(world, &["a:test"]);
        world.files_mut().write("/repo/a/fixtures/big/b.txt", "2");
        assert_eq!(setup.go(world, &["a:test"]), ["a:test cached"]);
        world.files_mut().write("/repo/a/fixtures/f.txt", "2");
        assert_eq!(
            setup.go(world, &["a:test"]),
            ["a:test ran fixtures/f.txt changed"]
        );
        world.files_mut().write("/repo/config/shared.cfg", "2");
        assert_eq!(
            setup.go(world, &["a:test"]),
            ["a:test ran ../config/shared.cfg changed"]
        );
        for (entry, problem) in [
            ("../../outside.txt", "which is outside the repository"),
            ("gone.txt", "which is not there"),
        ] {
            setup.projects[0].tasks[0].inputs = vec![entry.to_owned()];
            let rows = setup.go(world, &["a:test"]);
            assert!(
                rows[0].starts_with(&format!(
                    "a:test failed (urepo.toml: inputs of a:test names {entry}, {problem}"
                )),
                "{rows:?}"
            );
        }
    });
}

/// The value of a variable in `secrets` is `***` in the output that a run
/// shows and in the log, and a log holds no terminal codes.
#[test]
fn a_secret_never_shows_in_the_output_or_the_log() {
    sim::check(|world| {
        world.set_variable("TOKEN", "s3cr3t-value");
        world.process(|invocation| {
            let token = invocation.variable("TOKEN").unwrap_or_default().to_owned();
            Some(Behaviour::exit(1).stdout(format!("\u{1b}[31mbad token {token}\u{1b}[0m\n")))
        });
        let mut test = task("test", "pass", &[], &[]);
        test.secrets = vec!["TOKEN".to_owned()];
        let setup = Setup::of(vec![project("a", &[], vec![test])]);
        assert_eq!(
            setup.go(world, &["a:test"]),
            ["a:test failed (\u{1b}[31mbad token ***\u{1b}[0m) first run"]
        );
        let files = world.files();
        let logs: Vec<String> = files
            .paths()
            .filter(|path| path.starts_with(format!("{HOME}/logs")))
            .filter_map(|path| files.read(path))
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .collect();
        assert_eq!(logs, ["bad token ***\n"]);
    });
}

/// CODE2-9: a watch sees an edit made after its picture, such as during a
/// run, though nothing changes after the run.
#[test]
fn a_watch_sees_an_edit_made_during_the_run() {
    sim::check(|world| {
        prepare(world);
        let setup = Setup::of(projects("pass"));
        let listed = files();
        let waited = world
            .run(async |sys| {
                with_runner(
                    sys,
                    &setup.config,
                    &setup.projects,
                    &listed,
                    &[],
                    async |runner| {
                        let before = runner.look().await.unwrap();
                        sys.sleep(std::time::Duration::from_secs(1)).await;
                        urepo_sys::replace(sys, Path::new("/repo/a/app.py"), b"edited").unwrap();
                        runner.wait_for_change(&before).await
                    },
                )
                .await
            })
            .finished()
            .unwrap();
        assert_eq!(waited, Ok(()));
    });
}

/// A file whose name git gives with a replacement for bytes that are not
/// UTF-8 cannot be read, so its task fails and is never `cached`.
#[test]
fn a_file_name_that_is_not_utf8_fails_the_task() {
    sim::check(|world| {
        prepare(world);
        world.files_mut().write("/repo/a/bad\u{FFFD}.txt", "1");
        let setup = Setup::of(vec![project(
            "a",
            &[],
            vec![task("test", "pass", &[], &[])],
        )]);
        let rows = setup.go(world, &["a:test"]);
        assert!(
            rows[0]
                .starts_with("a:test failed (cannot read a/bad\u{FFFD}.txt: its name is not UTF-8"),
            "{rows:?}"
        );
    });
}
