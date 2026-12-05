//! The run of tasks, over many seeds of a simulated world: the rules of the
//! cache, of the keys, and of the order, as examples and as invariants over
//! generated repositories and edits.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use urepo_api::path::{below, inside, join};
use urepo_api::{
    Commit, Config, ExtensionError, History, HistoryError, Keys, Link, Port, Ports, Programs,
    Project, Task, TaskName, TaskNow, Tools, Workspace,
};
use urepo_sys::sim::{self, Behaviour, World};
use urepo_sys::{BoxFuture, Sys};

use crate::task::cache::Cache;
use crate::task::change::Reader;
use crate::task::run::{Finished, Options, Parts, Runner, State};

/// No pinned tool, and no other program.
struct NoTools;

impl Tools for NoTools {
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
        _: &'a Task,
    ) -> BoxFuture<'a, Result<Programs, ExtensionError>> {
        Box::pin(async { Ok(Programs::default()) })
    }
}

/// No port.
struct NoPorts;

impl Ports for NoPorts {
    fn ports<'a>(&'a self, _: &'a [Project]) -> BoxFuture<'a, Result<Vec<Port>, ExtensionError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// `~/.urepo` of the runner, which holds its locks and logs.
const HOME: &str = "/urepo";

/// The files of `/repo` as git lists them: each file on the disk, and each
/// of `given`, with a submodule or a repository inside as its folder.
struct Listed<'listed> {
    sys: &'listed dyn Sys,
    given: &'listed [String],
}

impl Listed<'_> {
    fn walk(&self, folder: &str, found: &mut Vec<String>) {
        let full = Path::new("/repo").join(folder);
        let Ok(entries) = self.sys.list(&full) else {
            return;
        };
        if folder != "." && entries.iter().any(|entry| entry.name == ".git") {
            found.push(folder.to_owned());
            return;
        }
        for entry in entries {
            let path = join(folder, &entry.name);
            match entry.kind {
                urepo_sys::Kind::Folder => self.walk(&path, found),
                urepo_sys::Kind::File | urepo_sys::Kind::Link => found.push(path),
            }
        }
    }
}

impl History for Listed<'_> {
    fn checkout<'a>(&'a self) -> BoxFuture<'a, Result<Commit, HistoryError>> {
        Box::pin(async { Err(not_here()) })
    }

    fn main<'a>(&'a self) -> BoxFuture<'a, Result<Commit, HistoryError>> {
        Box::pin(async { Err(not_here()) })
    }

    fn files<'a>(&'a self) -> BoxFuture<'a, Result<Vec<String>, HistoryError>> {
        Box::pin(async {
            let mut found = self.given.to_vec();
            self.walk(".", &mut found);
            found.sort();
            found.dedup();
            Ok(found)
        })
    }

    fn changes<'a>(
        &'a self,
        _: Option<&'a Commit>,
        _: &'a Commit,
    ) -> BoxFuture<'a, Result<Vec<urepo_api::Change>, HistoryError>> {
        Box::pin(async { Err(not_here()) })
    }

    fn on_main<'a>(&'a self, _: &'a Commit) -> BoxFuture<'a, Result<bool, HistoryError>> {
        Box::pin(async { Err(not_here()) })
    }

    fn read<'a>(
        &'a self,
        _: &'a Commit,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, HistoryError>> {
        Box::pin(async { Err(not_here()) })
    }
}

fn not_here() -> HistoryError {
    HistoryError {
        message: "a run reads no commit\n  fix: none, it is a test".to_owned(),
    }
}

/// Calls `body` with a runner of `projects` in `/repo` that asks `keys`,
/// where git tracks `tracked`, with its cache in `/cache`.
async fn with_keys<T>(
    sys: &dyn Sys,
    config: &Config,
    projects: &[Project],
    tracked: &[String],
    keys: &dyn Keys,
    body: impl AsyncFnOnce(&Runner<'_>) -> T,
) -> T {
    let root = Path::new("/repo");
    let results = Cache::new(sys, PathBuf::from("/cache"), root);
    let history = Listed { sys, given: &[] };
    let parts = Parts {
        keys,
        results: &results,
        tools: &NoTools,
        ports: &NoPorts,
        history: &history,
        languages: &[],
    };
    let runner = Runner::new(sys, root, Path::new(HOME), config, projects, tracked, parts);
    body(&runner).await
}

/// Calls `body` with a runner of `projects` in `/repo`, which holds `files`
/// and each file on its disk, of which git tracks `tracked`, with its cache
/// in `/cache`.
async fn with_runner<T>(
    sys: &dyn Sys,
    config: &Config,
    projects: &[Project],
    files: &[String],
    tracked: &[String],
    body: impl AsyncFnOnce(&Runner<'_>) -> T,
) -> T {
    let root = Path::new("/repo");
    let keys = Reader::new(sys, root, config, projects, tracked, &NoTools);
    let results = Cache::new(sys, PathBuf::from("/cache"), root);
    let history = Listed { sys, given: files };
    let parts = Parts {
        keys: &keys,
        results: &results,
        tools: &NoTools,
        ports: &NoPorts,
        history: &history,
        languages: &[],
    };
    let runner = Runner::new(sys, root, Path::new(HOME), config, projects, tracked, parts);
    body(&runner).await
}

fn task(name: &str, run: &str, after: &[&str], outputs: &[&str]) -> Task {
    Task {
        name: name.to_owned(),
        run: vec![run.to_owned()],
        after: after.iter().map(|after| (*after).to_owned()).collect(),
        outputs: outputs.iter().map(|output| (*output).to_owned()).collect(),
        env: Vec::new(),
        secrets: Vec::new(),
        from: "python".to_owned(),
        tools: Vec::new(),
        inputs: Vec::new(),
        services: false,
        shards: 1,
        retries: 0,
        runner: None,
        together: None,
    }
}

fn own_workspace(path: &str) -> Workspace {
    Workspace {
        path: path.to_owned(),
        ..Workspace::default()
    }
}

fn project(name: &str, needs: &[&str], tasks: Vec<Task>) -> Project {
    Project {
        name: name.to_owned(),
        path: name.to_owned(),
        lang: "python".to_owned(),
        workspace: own_workspace(name),
        locked: None,
        needs: needs
            .iter()
            .map(|needed| Link {
                project: (*needed).to_owned(),
                from: format!("{name}/pyproject.toml"),
                only_tests: false,
            })
            .collect(),
        deploy: None,
        tasks,
        services: None,
        tools: Vec::new(),
        failure: None,
    }
}

/// `a` needs `d`, and `c` has a build that writes `dist`.
fn projects(d_test: &str) -> Vec<Project> {
    vec![
        project("a", &["d"], vec![task("test", "pass", &["^test"], &[])]),
        project(
            "c",
            &[],
            vec![
                task("build", "build", &["^build"], &["dist"]),
                task("dev", "serve", &[], &[]),
                task("test", "pass", &["build"], &[]),
            ],
        ),
        project("d", &[], vec![task("test", d_test, &["^test"], &[])]),
    ]
}

fn files() -> Vec<String> {
    ["a/app.py", "c/index.html", "d/prices.py"]
        .map(str::to_owned)
        .to_vec()
}

/// A world with the files of the projects, where `build` writes
/// `dist/index.html`, a command that holds `fail` fails, and every other
/// command passes. It keeps each command that starts, with its folder.
fn prepare(world: &mut World) -> Arc<Mutex<Vec<String>>> {
    let files = world.files_mut();
    files.write("/repo/a/app.py", "import prices");
    files.write("/repo/c/index.html", "<h1>");
    files.write("/repo/d/prices.py", "def total(prices): ...");
    let started: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&started);
    world.process(move |invocation| {
        let script = invocation.script()?.to_owned();
        let folder = invocation.folder().to_string_lossy().into_owned();
        seen.lock().unwrap().push(format!("{script} in {folder}"));
        Some(if script.contains("fail") {
            Behaviour::exit(1).stdout("assert 3 == 4\n")
        } else if script.starts_with("build") {
            Behaviour::exit(0).writes("dist/index.html", "<h1>")
        } else {
            Behaviour::exit(0)
        })
    });
    started
}

fn config() -> Config {
    Config {
        check: vec!["test".to_owned()],
        ..Config::default()
    }
}

/// Runs `selected` with `config` and `files`, and returns each row as
/// `task state reason`.
fn run_with(
    world: &mut World,
    config: &Config,
    projects: &[Project],
    files: &[String],
    selected: &[&str],
) -> Vec<String> {
    let selected: Vec<TaskName> = selected.iter().map(|name| name.parse().unwrap()).collect();
    let finished: Vec<Finished> = world
        .run(async |sys| {
            with_runner(sys, config, projects, files, &[], async |runner| {
                runner.run(&selected, &Options::default()).await.unwrap()
            })
            .await
        })
        .finished()
        .unwrap();
    finished.iter().map(row).collect()
}

fn run(world: &mut World, projects: &[Project], selected: &[&str]) -> Vec<String> {
    run_with(world, &config(), projects, &files(), selected)
}

fn row(finished: &Finished) -> String {
    let state = match &finished.state {
        State::Ran => "ran".to_owned(),
        State::Cached => "cached".to_owned(),
        State::Failed { output } => format!("failed ({})", output.trim_end()),
        State::Skipped { failed } => format!("skipped for {failed}"),
    };
    let reason = finished
        .reason
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_default();
    format!("{} {state} {reason}", finished.task)
        .trim_end()
        .to_owned()
}

#[test]
fn a_task_is_cached_until_what_it_reads_changes() {
    sim::check(|world| {
        let started = prepare(world);
        let projects = projects("pass");
        assert_eq!(
            run(world, &projects, &["a:test"]),
            ["d:test ran first run", "a:test ran first run"]
        );
        assert_eq!(
            run(world, &projects, &["a:test"]),
            ["a:test cached", "d:test cached"]
        );
        world
            .files_mut()
            .write("/repo/d/prices.py", "def total(prices): return 0");
        assert_eq!(
            run(world, &projects, &["a:test"]),
            ["d:test ran prices.py changed", "a:test ran needs d"]
        );
        world
            .files_mut()
            .write("/repo/a/app.py", "import prices as p");
        assert_eq!(
            run(world, &projects, &["a:test", "d:test"]),
            ["a:test ran app.py changed", "d:test cached"]
        );
        assert_eq!(started.lock().unwrap().len(), 5);
    });
}

#[test]
fn a_task_that_no_check_task_needs_and_that_has_no_outputs_runs_each_time() {
    sim::check(|world| {
        let started = prepare(world);
        let projects = projects("pass");
        for _ in 0..2 {
            assert_eq!(
                run(world, &projects, &["c:dev"]),
                ["c:dev ran runs each time"]
            );
        }
        assert_eq!(started.lock().unwrap().len(), 2);
    });
}

#[test]
fn a_task_that_a_check_task_waits_for_or_that_has_outputs_is_cached() {
    sim::check(|world| {
        prepare(world);
        let mut projects = projects("pass");
        projects[1].tasks[0].outputs.clear();
        run(world, &projects, &["c:test"]);
        // With no outputs, `dist` is a new file of the project that c:build
        // made, so the first result is not kept.
        run(world, &projects, &["c:test"]);
        assert_eq!(
            run(world, &projects, &["c:build"]),
            ["c:build cached"],
            "c:test, a check task, waits for c:build"
        );
        let mut config = config();
        config.check.clear();
        let mut projects = self::projects("pass");
        projects[1].tasks[2].after.clear();
        run_with(world, &config, &projects, &files(), &["c:build"]);
        assert_eq!(
            run_with(world, &config, &projects, &files(), &["c:build"]),
            ["c:build cached"],
            "c:build has outputs"
        );
    });
}

#[test]
fn a_change_to_a_task_that_it_waits_for_in_its_own_project_runs_it_again() {
    sim::check(|world| {
        prepare(world);
        let mut projects = projects("pass");
        run(world, &projects, &["c:test"]);
        assert_eq!(
            run(world, &projects, &["c:test"]),
            ["c:build cached", "c:test cached"]
        );
        projects[1].tasks[0].run = vec!["build --mode broken".to_owned()];
        assert_eq!(
            run(world, &projects, &["c:test"]),
            ["c:build ran command changed", "c:test ran after c:build"]
        );
    });
}

/// `api` and `models` in one workspace at the root, with a manifest and a
/// lockfile there.
fn workspace(locked: [Option<&str>; 2]) -> Vec<Project> {
    let workspace = Workspace {
        path: ".".to_owned(),
        files: vec!["pyproject.toml".to_owned(), "uv.lock".to_owned()],
        lockfile: Some("uv.lock".to_owned()),
        ..Workspace::default()
    };
    ["api", "models"]
        .into_iter()
        .zip(locked)
        .map(|(name, locked)| {
            let mut found = project(name, &[], vec![task("test", "pass", &[], &[])]);
            found.path = format!("packages/{name}");
            found.workspace = workspace.clone();
            found.locked = locked.map(str::to_owned);
            found
        })
        .collect()
}

fn workspace_files(world: &mut World) -> Vec<String> {
    let files = world.files_mut();
    files.write("/repo/pyproject.toml", "[tool.uv.workspace]");
    files.write("/repo/uv.lock", "version = 1");
    files.write("/repo/packages/api/app.py", "app");
    files.write("/repo/packages/models/m.py", "m");
    [
        "packages/api/app.py",
        "packages/models/m.py",
        "pyproject.toml",
        "uv.lock",
    ]
    .map(str::to_owned)
    .to_vec()
}

#[test]
fn a_change_to_a_root_file_of_its_workspace_runs_it_again() {
    sim::check(|world| {
        prepare(world);
        let files = workspace_files(world);
        let projects = workspace([None, None]);
        let selected = ["api:test", "models:test"];
        run_with(world, &config(), &projects, &files, &selected);
        world.files_mut().write("/repo/uv.lock", "version = 2");
        assert_eq!(
            run_with(world, &config(), &projects, &files, &selected),
            [
                "api:test ran uv.lock changed",
                "models:test ran uv.lock changed"
            ]
        );
        world
            .files_mut()
            .write("/repo/pyproject.toml", "[tool.uv.workspace]\n# x");
        assert_eq!(
            run_with(world, &config(), &projects, &files, &selected),
            [
                "api:test ran pyproject.toml changed",
                "models:test ran pyproject.toml changed"
            ]
        );
    });
}

#[test]
fn a_lockfile_change_runs_only_the_projects_whose_locked_packages_changed() {
    sim::check(|world| {
        prepare(world);
        let files = workspace_files(world);
        let selected = ["api:test", "models:test"];
        let projects = workspace([Some("httpx 1"), Some("pydantic 2")]);
        run_with(world, &config(), &projects, &files, &selected);
        world.files_mut().write("/repo/uv.lock", "version = 2");
        let projects = workspace([Some("httpx 2"), Some("pydantic 2")]);
        assert_eq!(
            run_with(world, &config(), &projects, &files, &selected),
            ["api:test ran uv.lock changed", "models:test cached"]
        );
    });
}

#[test]
fn the_executable_bit_and_the_target_of_a_link_are_read() {
    sim::check(|world| {
        prepare(world);
        let projects = projects("pass");
        world.files_mut().link("../a", "/repo/d/afolder");
        let mut files = files();
        files.push("d/afolder".to_owned());
        run_with(world, &config(), &projects, &files, &["d:test"]);
        world.files_mut().set_executable("/repo/d/prices.py", true);
        assert_eq!(
            run_with(world, &config(), &projects, &files, &["d:test"]),
            ["d:test ran prices.py changed"]
        );
        world.files_mut().remove("/repo/d/afolder");
        world.files_mut().link("../c", "/repo/d/afolder");
        assert_eq!(
            run_with(world, &config(), &projects, &files, &["d:test"]),
            ["d:test ran afolder changed"]
        );
    });
}

#[test]
fn a_task_with_no_outputs_that_a_check_task_waits_for_keeps_its_result_on_this_machine_only() {
    sim::check(|world| {
        prepare(world);
        let mut projects = projects("pass");
        projects[1].tasks[0].outputs.clear();
        run(world, &projects, &["c:test"]);
        // With no outputs, `dist` is a new file of the project that c:build
        // made, so the first result is not kept.
        run(world, &projects, &["c:test"]);
        assert_eq!(run(world, &projects, &["c:build"]), ["c:build cached"]);
        let files = world.files();
        let kept = |folder: &str| {
            files
                .paths()
                .filter(|path| {
                    path.parent() == Some(Path::new(folder))
                        && path
                            .extension()
                            .is_some_and(|extension| extension == "json")
                })
                .count()
        };
        assert_eq!(
            (kept("/cache/tasks"), kept("/cache/machine/tasks")),
            (2, 1),
            "c:test is shared, for the first and the second c:build, and c:build stays on this machine"
        );
    });
}

#[test]
fn a_task_with_secrets_keeps_its_result_on_this_machine_only() {
    sim::check(|world| {
        prepare(world);
        let mut projects = projects("pass");
        projects[2].tasks[0].secrets = vec!["TOKEN".to_owned()];
        run(world, &projects, &["d:test"]);
        assert_eq!(run(world, &projects, &["d:test"]), ["d:test cached"]);
        let shared: Vec<PathBuf> = world
            .files()
            .paths()
            .filter(|path| path.starts_with("/cache/tasks"))
            .map(Path::to_path_buf)
            .collect();
        assert!(shared.is_empty(), "{shared:?}");
    });
}

#[test]
fn a_task_that_fails_skips_what_waits_for_it_and_runs_again() {
    sim::check(|world| {
        prepare(world);
        let projects = projects("fail");
        assert_eq!(
            run(world, &projects, &["a:test"]),
            [
                "d:test failed (assert 3 == 4) first run",
                "a:test skipped for d:test",
            ]
        );
        assert_eq!(
            run(world, &projects, &["a:test"]),
            [
                "d:test failed (assert 3 == 4) no cached result",
                "a:test skipped for d:test",
            ],
            "a task that failed ran before, so its next run is no first run"
        );
    });
}

#[test]
fn a_cached_task_puts_its_outputs_back() {
    sim::check(|world| {
        prepare(world);
        let projects = projects("pass");
        assert_eq!(
            run(world, &projects, &["c:build"]),
            ["c:build ran first run"]
        );
        world.files_mut().remove("/repo/c/dist");
        assert_eq!(run(world, &projects, &["c:build"]), ["c:build cached"]);
        assert_eq!(
            world.files().read("/repo/c/dist/index.html"),
            Some(&b"<h1>"[..])
        );
    });
}

#[test]
fn a_task_whose_outputs_hold_a_tracked_file_fails_before_it_runs() {
    sim::check(|world| {
        let started = prepare(world);
        let mut projects = projects("pass");
        projects[1].tasks[0].outputs = vec![".".to_owned()];
        let config = config();
        let files = files();
        let tracked = files.clone();
        let rows: Vec<String> = world
            .run(async |sys| {
                with_runner(sys, &config, &projects, &files, &tracked, async |runner| {
                    runner
                        .run(&["c:test".parse().unwrap()], &Options::default())
                        .await
                        .unwrap()
                })
                .await
            })
            .finished()
            .unwrap()
            .iter()
            .map(row)
            .collect();
        assert_eq!(
            rows[0],
            "c:build failed (c:build writes \".\", which is not a path inside the folder of its project\n  fix: write each output of c:build as a path in the folder of its project, such as \"dist\", in urepo.toml)"
        );
        projects[1].tasks[0].outputs = vec!["dist".to_owned()];
        world
            .files_mut()
            .write("/repo/c/dist/index.html", "tracked");
        let tracked = vec!["c/dist/index.html".to_owned()];
        let rows: Vec<String> = world
            .run(async |sys| {
                with_runner(sys, &config, &projects, &files, &tracked, async |runner| {
                    runner
                        .run(&["c:test".parse().unwrap()], &Options::default())
                        .await
                        .unwrap()
                })
                .await
            })
            .finished()
            .unwrap()
            .iter()
            .map(row)
            .collect();
        assert_eq!(
            rows,
            [
                "c:build failed (c:build writes dist, which holds c/dist/index.html, a file that git tracks\n  fix: remove \"dist\" from outputs in [project.c.task.build], or git rm --cached c/dist/index.html)",
                "c:test skipped for c:build"
            ]
        );
        assert!(started.lock().unwrap().is_empty());
        assert_eq!(
            world.files().read("/repo/c/dist/index.html"),
            Some(&b"tracked"[..])
        );
    });
}

#[test]
fn a_cached_output_is_never_put_back_over_a_file_that_urepo_did_not_write() {
    sim::check(|world| {
        prepare(world);
        let projects = projects("pass");
        run(world, &projects, &["c:build"]);
        world.files_mut().write("/repo/c/dist/stale.js", "mine");
        assert_eq!(
            run(world, &projects, &["c:build"]),
            ["c:build ran dist/stale.js is not from this task"]
        );
        assert_eq!(
            world.files().read("/repo/c/dist/stale.js"),
            Some(&b"mine"[..])
        );
        world.files_mut().remove("/repo/c/dist/stale.js");
        world.files_mut().write("/repo/c/dist/index.html", "<h1>");
        assert_eq!(run(world, &projects, &["c:build"]), ["c:build cached"]);
    });
}

#[test]
fn an_output_is_read_only_by_the_tasks_that_wait_for_its_task() {
    sim::check(|world| {
        prepare(world);
        let projects = projects("pass");
        let mut files = files();
        files.push("c/dist/index.html".to_owned());
        run_with(world, &config(), &projects, &files, &["c:test"]);
        world
            .files_mut()
            .write("/repo/c/dist/index.html", "edited by hand");
        assert_eq!(
            run_with(world, &config(), &projects, &files, &["c:test"]),
            [
                "c:build ran dist/index.html is not from this task",
                "c:test cached"
            ],
            "c:test reads dist through the key of c:build, which it waits for, and the build does not overwrite the edit"
        );
        assert_eq!(
            world.files().read("/repo/c/dist/index.html"),
            Some(&b"<h1>"[..])
        );
    });
}

#[test]
fn the_dependencies_install_again_when_a_folder_that_the_install_makes_is_gone() {
    sim::check(|world| {
        let started = prepare(world);
        let files = workspace_files(world);
        let mut projects = workspace([None, None]);
        for project in &mut projects {
            project.workspace.install = Some("sync".to_owned());
            project.workspace.made = vec![".venv".to_owned()];
        }
        let selected = ["api:test"];
        let syncs = |started: &Arc<Mutex<Vec<String>>>| {
            started
                .lock()
                .unwrap()
                .iter()
                .filter(|call| call.starts_with("sync"))
                .count()
        };
        run_with(world, &config(), &projects, &files, &selected);
        world.files_mut().create_folder("/repo/.venv");
        world
            .files_mut()
            .write("/repo/packages/api/app.py", "app 2");
        run_with(world, &config(), &projects, &files, &selected);
        assert_eq!(syncs(&started), 1, "the install made .venv");
        world.files_mut().remove("/repo/.venv");
        world
            .files_mut()
            .write("/repo/packages/api/app.py", "app 3");
        run_with(world, &config(), &projects, &files, &selected);
        assert_eq!(syncs(&started), 2, ".venv is gone");
    });
}

#[test]
fn the_dependencies_of_a_workspace_install_once_before_its_first_task() {
    sim::check(|world| {
        let started = prepare(world);
        let files = workspace_files(world);
        let mut projects = workspace([None, None]);
        for project in &mut projects {
            project.workspace.install = Some("sync".to_owned());
            project.workspace.stub = vec!["pyproject.toml".to_owned()];
        }
        let selected = ["api:test", "models:test"];
        run_with(world, &config(), &projects, &files, &selected);
        let syncs = |started: &Arc<Mutex<Vec<String>>>| {
            started
                .lock()
                .unwrap()
                .iter()
                .filter(|call| call.starts_with("sync"))
                .count()
        };
        assert_eq!(syncs(&started), 1);
        world
            .files_mut()
            .write("/repo/packages/api/app.py", "app 2");
        run_with(world, &config(), &projects, &files, &selected);
        assert_eq!(syncs(&started), 1, "a source file installs nothing");
        world
            .files_mut()
            .write("/repo/packages/models/pyproject.toml", "[project]");
        let mut files = files;
        files.push("packages/models/pyproject.toml".to_owned());
        let rows = run_with(world, &config(), &projects, &files, &selected);
        assert_eq!(syncs(&started), 2, "a manifest of a member installs again");
        assert_eq!(rows.len(), 2, "the install has no row: {rows:?}");
        for project in &mut projects {
            project.workspace.install = Some("sync-fail".to_owned());
        }
        world.files_mut().write("/repo/uv.lock", "version = 3");
        let rows = run_with(world, &config(), &projects, &files, &selected);
        let failed: Vec<&String> = rows
            .iter()
            .filter(|row| row.contains("failed (sync-fail failed at the root:"))
            .collect();
        assert_eq!(failed.len(), 1, "one row fails with the install: {rows:?}");
        let first = failed[0].split(' ').next().unwrap_or_default();
        assert!(
            rows.iter()
                .any(|row| row.contains(&format!("skipped for {first}"))),
            "the other task is skipped for the first: {rows:?}"
        );
    });
}

#[test]
fn a_task_installs_the_dependencies_of_each_project_that_it_needs() {
    sim::check(|world| {
        let started = prepare(world);
        let mut projects = vec![
            project("a", &["d"], vec![task("test", "pass", &[], &[])]),
            project("d", &[], vec![task("test", "pass", &[], &[])]),
        ];
        for project in &mut projects {
            project.workspace.install = Some("install".to_owned());
        }
        let rows = run(world, &projects, &["a:test"]);
        assert_eq!(rows, ["a:test ran first run"]);
        let started = started.lock().unwrap().clone();
        let position = |call: &str| started.iter().position(|seen| seen == call);
        let test = position("pass in /repo/a").expect("a:test ran");
        for folder in ["a", "d"] {
            let install = position(&format!("install in /repo/{folder}"));
            assert!(
                install.is_some_and(|install| install < test),
                "{folder} installs before a:test: {started:?}"
            );
        }
    });
}

#[test]
fn a_plan_runs_nothing_and_says_why() {
    sim::check(|world| {
        let started = prepare(world);
        let projects = projects("pass");
        run(world, &projects, &["d:test"]);
        world
            .files_mut()
            .write("/repo/d/prices.py", "def total(prices): return 0");
        let config = config();
        let files = files();
        let planned = world
            .run(async |sys| {
                with_runner(sys, &config, &projects, &files, &[], async |runner| {
                    runner
                        .plan(
                            &["a:test".parse().unwrap(), "c:dev".parse().unwrap()],
                            &Options::default(),
                        )
                        .await
                        .unwrap()
                })
                .await
            })
            .finished()
            .unwrap();
        let shown: Vec<String> = planned
            .iter()
            .map(|planned| {
                let reason = planned
                    .reason
                    .as_ref()
                    .map_or_else(|| "cached".to_owned(), ToString::to_string);
                format!("{} {reason}", planned.task)
            })
            .collect();
        assert_eq!(
            shown,
            [
                "c:dev runs each time",
                "d:test prices.py changed",
                "a:test first run"
            ]
        );
        assert_eq!(started.lock().unwrap().len(), 1);
    });
}

/// A source of numbers for the generated scenarios, from the seed of the
/// world.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(bound).unwrap()).unwrap()
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

/// A generated repository: projects `p0` to `pN`, each needing some of the
/// ones before it, some of them in one workspace at `ws` with a root file
/// that its language names, another file at its top, and a lockfile. A
/// project can be at the root, can hold a repository of its own, can lack
/// `build`, and can have a tracked file in the output of `build`. Its tasks
/// can change the files that they read. A project can be the twin of
/// another, with the same files and commands in another folder. The `test`
/// of a project of the workspace can run in one process with the others,
/// unless the file replaced its command, as the file does.
struct Generated {
    projects: Vec<Project>,
    tracked: Vec<String>,
    config: Config,
}

const TASKS: [&str; 6] = ["build", "test", "lint", "dev", "fmt", "gen"];

fn generate(numbers: &mut Numbers, world: &mut World) -> Generated {
    let count = 2 + numbers.below(4);
    let shared = Workspace {
        path: "ws".to_owned(),
        files: vec!["root.toml".to_owned(), "root.lock".to_owned()],
        lockfile: Some("root.lock".to_owned()),
        ..Workspace::default()
    };
    for (file, text) in [
        ("/repo/ws/root.toml", "root"),
        ("/repo/ws/root.lock", "lock"),
        ("/repo/ws/ruff.toml", "1"),
        ("/repo/top.txt", "1"),
    ] {
        world.files_mut().write(file, text);
    }
    let mut tracked = vec!["ws/root.lock".to_owned(), "ws/root.toml".to_owned()];
    let mut projects = Vec::new();
    for index in 0..count {
        let name = format!("p{index}");
        let in_workspace = numbers.chance(50);
        let path = if in_workspace {
            format!("ws/{name}")
        } else {
            name.clone()
        };
        let needs: Vec<String> = (0..index)
            .filter(|_| numbers.chance(40))
            .map(|needed| format!("p{needed}"))
            .collect();
        let needs: Vec<&str> = needs.iter().map(String::as_str).collect();
        let twin = numbers.chance(25);
        let command = |task: &str| {
            if twin {
                format!("{task}-twin")
            } else {
                format!("{task}-{name}")
            }
        };
        let mut tasks = vec![
            task("build", &command("build"), &["^build"], &["out"]),
            task("test", &command("test"), &["^test"], &[]),
            task("lint", &format!("lint-{name}"), &[], &[]),
            task("dev", &format!("dev-{name}"), &[], &[]),
            task("fmt", &format!("fmt-{name}"), &[], &[]),
            task("gen", &format!("gen-{name}"), &[], &[]),
        ];
        for (chance, wait) in [(40, "build"), (30, "fmt"), (30, "gen")] {
            if numbers.chance(chance) {
                tasks[1].after.push(wait.to_owned());
            }
        }
        if numbers.chance(30) {
            tasks[2].env = vec!["MODE".to_owned(), "LEVEL".to_owned()];
        }
        if numbers.chance(30) {
            tasks[1].secrets = vec!["TOKEN".to_owned()];
        }
        if numbers.chance(20) {
            tasks.remove(0);
            tasks[0].after.retain(|after| after != "build");
        }
        if in_workspace && numbers.chance(60) {
            let at = usize::from(tasks[0].name == "build");
            let test = &mut tasks[at];
            if numbers.chance(25) {
                test.run = vec![format!("file-{name}")];
                test.from = urepo_api::FILE.to_owned();
            } else {
                test.together = Some(urepo_api::Together {
                    run: vec!["unit {each}".to_owned()],
                    each: format!("-p {name}"),
                    failed: Some(format!("`-p {name} ")),
                });
            }
        }
        let mut found = project(&name, &needs, tasks);
        found.path.clone_from(&path);
        if in_workspace {
            found.workspace = shared.clone();
            found.locked = numbers.chance(50).then(|| format!("{name} 1"));
        } else {
            found.workspace = own_workspace(&path);
        }
        for file in ["a.txt", "b.txt"] {
            let file = join(&path, file);
            world.files_mut().write(format!("/repo/{file}"), "1");
            tracked.push(file);
        }
        if numbers.chance(30) {
            world
                .files_mut()
                .write(format!("/repo/{path}/vendor/.git/HEAD"), "1");
            world
                .files_mut()
                .write(format!("/repo/{path}/vendor/lib.txt"), "1");
        }
        if numbers.chance(15) {
            let file = join(&path, "out/t.txt");
            world.files_mut().write(format!("/repo/{file}"), "1");
            tracked.push(file);
        }
        projects.push(found);
    }
    if numbers.chance(30) {
        let mut root = project("top", &[], vec![task("test", "test-top", &[], &[])]);
        root.path = ".".to_owned();
        root.workspace = own_workspace(".");
        projects.push(root);
    }
    tracked.sort();
    let mut config = Config {
        check: vec!["test".to_owned()],
        ..Config::default()
    };
    if numbers.chance(50) {
        config.env.insert("LEVEL".to_owned(), "1".to_owned());
    }
    Generated {
        projects,
        tracked,
        config,
    }
}

/// The tasks that `task` waits for, from its `after`, found here and not by
/// urepo: `^name` reaches through a project that lacks `name`.
fn waits_by_hand(generated: &Generated, task: &TaskName) -> Vec<TaskName> {
    let by_name: BTreeMap<&str, &Project> = generated
        .projects
        .iter()
        .map(|project| (project.name.as_str(), project))
        .collect();
    let project = by_name[task.project.as_str()];
    let found = project.task(&task.task).unwrap();
    let mut waits = BTreeSet::new();
    for after in &found.after {
        match after.strip_prefix('^') {
            Some(name) => {
                let mut seen = BTreeSet::from([project.name.as_str()]);
                let mut queue: Vec<&str> = project
                    .needs
                    .iter()
                    .map(|link| link.project.as_str())
                    .collect();
                while let Some(needed) = queue.pop() {
                    if !seen.insert(needed) {
                        continue;
                    }
                    let needed = by_name[needed];
                    if needed.task(name).is_some() {
                        waits.insert(TaskName::new(&needed.name, name));
                    } else {
                        queue.extend(needed.needs.iter().map(|link| link.project.as_str()));
                    }
                }
            }
            None => {
                waits.insert(TaskName::new(&project.name, after));
            }
        }
    }
    waits.into_iter().collect()
}

/// Whether urepo may cache `task`, found here and not by urepo: a check
/// task, a task that a check task waits for, or a task with `outputs`.
fn cacheable_by_hand(generated: &Generated, task: &TaskName) -> bool {
    let mut queue: Vec<TaskName> = generated
        .projects
        .iter()
        .flat_map(|project| {
            generated
                .config
                .check
                .iter()
                .filter(|name| project.task(name).is_some())
                .map(|name| TaskName::new(&project.name, name))
        })
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(next) = queue.pop() {
        if seen.insert(next.clone()) {
            queue.extend(waits_by_hand(generated, &next));
        }
    }
    let outputs = generated
        .projects
        .iter()
        .find(|project| project.name == task.project)
        .and_then(|project| project.task(&task.task))
        .is_some_and(|found| !found.outputs.is_empty());
    seen.contains(task) || outputs
}

/// What `task` reads at this moment, taken straight from the disk of `sys`:
/// its definition, the variables that it gets and reads, each file below
/// the folder of its project and of each project that it needs, but a file
/// that git does not track in an output, the files at the top of their
/// workspaces, and what each task that it waits for read when it started.
/// Two runs with equal views must give the same result.
fn view(
    sys: &dyn Sys,
    generated: &Generated,
    task: &TaskName,
    started: &BTreeMap<TaskName, String>,
) -> String {
    let project = generated
        .projects
        .iter()
        .find(|project| project.name == task.project)
        .unwrap();
    let found = project.task(&task.task).unwrap();
    let mut read = vec![format!("{found:?}")];
    for variable in &found.env {
        let value = generated
            .config
            .env
            .get(variable)
            .cloned()
            .or_else(|| sys.variable(variable));
        read.push(format!("{variable}={value:?}"));
    }
    for (name, value) in &generated.config.env {
        read.push(format!("[env] {name}={value}"));
    }
    let mut readers = vec![project];
    let mut index = 0;
    while let Some(reader) = readers.get(index).copied() {
        index += 1;
        for link in &reader.needs {
            let needed = generated
                .projects
                .iter()
                .find(|other| other.name == link.project)
                .unwrap();
            if !readers.iter().any(|seen| seen.name == needed.name) {
                readers.push(needed);
            }
        }
    }
    let outputs: Vec<String> = generated
        .projects
        .iter()
        .flat_map(|project| {
            project.tasks.iter().flat_map(|task| {
                task.outputs
                    .iter()
                    .map(|output| join(&project.path, output))
            })
        })
        .collect();
    let mut files = Vec::new();
    disk_files(sys, ".", &mut files);
    for reader in readers {
        for file in &files {
            let untracked = !generated.tracked.contains(file);
            if !inside(file, &reader.path)
                || untracked && outputs.iter().any(|output| inside(file, output))
            {
                continue;
            }
            read.push(format!(
                "{} reads {file}: {}",
                reader.name,
                content(sys, file)
            ));
        }
        let workspace = &reader.workspace;
        let mut root: BTreeSet<String> = workspace
            .files
            .iter()
            .map(|name| join(&workspace.path, name))
            .collect();
        root.extend(
            files
                .iter()
                .filter(|file| {
                    below(file, &workspace.path).is_some_and(|name| !name.contains('/'))
                        && file.as_str() != "urepo.toml"
                })
                .cloned(),
        );
        for file in root {
            if workspace
                .lockfile
                .as_ref()
                .map(|name| join(&workspace.path, name))
                == Some(file.clone())
                && let Some(locked) = &reader.locked
            {
                read.push(format!("{} root {file}: locked {locked}", reader.name));
            } else {
                read.push(format!(
                    "{} root {file}: {}",
                    reader.name,
                    content(sys, &file)
                ));
            }
        }
    }
    for wait in waits_by_hand(generated, task) {
        let seen = started.get(&wait).map_or("not started", String::as_str);
        read.push(format!("{wait} read {seen}"));
    }
    read.join("\n")
}

/// Each file below `folder` of `/repo`, with no folder of a repository
/// inside it.
fn disk_files(sys: &dyn Sys, folder: &str, found: &mut Vec<String>) {
    let Ok(entries) = sys.list(&Path::new("/repo").join(folder)) else {
        return;
    };
    for entry in entries {
        let path = join(folder, &entry.name);
        match entry.kind {
            urepo_sys::Kind::Folder if entry.name == ".git" => {}
            urepo_sys::Kind::Folder => disk_files(sys, &path, found),
            urepo_sys::Kind::File | urepo_sys::Kind::Link => found.push(path),
        }
    }
}

fn content(sys: &dyn Sys, file: &str) -> String {
    let path = Path::new("/repo").join(file);
    match sys.metadata(&path).ok().flatten() {
        None => "none".to_owned(),
        Some(metadata) => format!(
            "{:?} {} {:?}",
            metadata.kind,
            metadata.executable,
            sys.read(&path).ok()
        ),
    }
}

/// Keys of the reader of urepo, which also note what each task reads by
/// [`view`] each time that urepo keys it.
struct Watched<'watched> {
    reader: Reader<'watched>,
    sys: &'watched dyn Sys,
    generated: &'watched Generated,
    views: Mutex<BTreeMap<TaskName, Vec<String>>>,
}

impl Keys for Watched<'_> {
    fn key<'a>(
        &'a self,
        now: TaskNow<'a>,
    ) -> BoxFuture<'a, Result<urepo_api::Key, ExtensionError>> {
        Box::pin(async move {
            let started: BTreeMap<TaskName, String> = self
                .views
                .lock()
                .unwrap()
                .iter()
                .filter_map(|(task, views)| Some((task.clone(), views.first()?.clone())))
                .collect();
            let seen = view(self.sys, self.generated, now.task, &started);
            self.views
                .lock()
                .unwrap()
                .entry(now.task.clone())
                .or_default()
                .push(seen);
            self.reader.key(now).await
        })
    }

    fn reason(
        &self,
        task: &TaskName,
        now: &urepo_api::Key,
        last: Option<&serde_json::Value>,
    ) -> urepo_api::Reason {
        self.reader.reason(task, now, last)
    }
}

/// One random edit of the repository or of what a task reads.
fn edit(numbers: &mut Numbers, world: &mut World, generated: &mut Generated) {
    let disk = world.files();
    let mut files: Vec<String> = disk
        .paths()
        .filter(|path| disk.read(path).is_some())
        .filter_map(|path| path.strip_prefix("/repo/").ok())
        .map(|path| path.to_string_lossy().into_owned())
        .filter(|path| !path.contains(".git"))
        .collect();
    files.sort();
    if files.is_empty() {
        return;
    }
    let file = files[numbers.below(files.len())].clone();
    let path = format!("/repo/{file}");
    match numbers.below(11) {
        0 => world
            .files_mut()
            .write(&path, format!("{}", numbers.next() % 3)),
        1 => {
            let executable = world
                .files()
                .metadata(&path)
                .is_some_and(|metadata| !metadata.executable);
            world.files_mut().set_executable(&path, executable);
        }
        2 => world.files_mut().remove(&path),
        3 => {
            let project = &generated.projects[numbers.below(generated.projects.len())];
            let added = join(&project.path, &format!("new{}.txt", numbers.below(3)));
            world.files_mut().write(format!("/repo/{added}"), "new");
        }
        4 => {
            let index = numbers.below(generated.projects.len());
            let tasks = &mut generated.projects[index].tasks;
            let task = numbers.below(tasks.len());
            let run = &mut tasks[task].run[0];
            *run = format!("{run}{}", if numbers.chance(20) { "-fail" } else { "+" });
        }
        5 => {
            let index = numbers.below(generated.projects.len());
            let project = &mut generated.projects[index];
            if project.locked.is_some() {
                project.locked = Some(format!("{} {}", project.name, numbers.below(3)));
            }
        }
        6 => world.set_variable("MODE", format!("{}", numbers.below(3))),
        7 => {
            generated
                .config
                .env
                .insert("LEVEL".to_owned(), format!("{}", numbers.below(3)));
        }
        8 => world.set_variable("LEVEL", format!("{}", numbers.below(3))),
        9 => {
            for name in ["HOME", "TOKEN", "LANG"] {
                world.set_variable(name, format!("{}", numbers.below(3)));
            }
        }
        _ => {
            let project = &generated.projects[numbers.below(generated.projects.len())];
            let lib = join(&project.path, "vendor/lib.txt");
            if world.files().read(format!("/repo/{lib}")).is_some() {
                world
                    .files_mut()
                    .write(format!("/repo/{lib}"), format!("{}", numbers.below(3)));
            }
        }
    }
}

/// The invariant of the keys: no task is `cached` when what it reads, at
/// the moment that urepo keys it, differs from what it read in each run
/// that passed and whose result urepo kept. A run of a task that changed
/// what it read keeps no result. Each task runs at most one time in a run.
/// Each round reads the file and the projects again with a new runner and
/// keeps only the cache, as each round of `--watch` does.
#[test]
fn no_task_is_cached_when_what_it_reads_differs_from_every_run_that_passed() {
    sim::check(|world| {
        let mut numbers = Numbers(world.seed());
        world.set_processors(1 + numbers.below(4));
        let started: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen = Arc::clone(&started);
        world.process(move |invocation| {
            let script = invocation.script()?.to_owned();
            let folder = invocation.folder().to_string_lossy().into_owned();
            seen.lock().unwrap().push(format!("{script} in {folder}"));
            Some(if script.contains("fail") {
                Behaviour::exit(1)
            } else if script.starts_with("build") {
                Behaviour::exit(0).writes("out/x", "built")
            } else if script.starts_with("fmt") {
                Behaviour::exit(0).writes("a.txt", "1")
            } else if script.starts_with("gen") {
                Behaviour::exit(0).writes("gen.txt", "ok")
            } else {
                Behaviour::exit(0)
            })
        });
        let mut generated = generate(&mut numbers, world);
        let mut passed: BTreeMap<TaskName, BTreeSet<String>> = BTreeMap::new();
        for _ in 0..6 {
            for _ in 0..numbers.below(3) {
                edit(&mut numbers, world, &mut generated);
            }
            let mut selected: Vec<String> = Vec::new();
            for project in &generated.projects {
                for task in TASKS {
                    if project.task(task).is_some() && numbers.chance(30) {
                        selected.push(format!("{}:{task}", project.name));
                    }
                }
            }
            let selected: Vec<TaskName> =
                selected.iter().map(|name| name.parse().unwrap()).collect();
            started.lock().unwrap().clear();
            let (finished, views) = world
                .run(async |sys| {
                    let generated = &generated;
                    let root = Path::new("/repo");
                    let watched = Watched {
                        reader: Reader::new(
                            sys,
                            root,
                            &generated.config,
                            &generated.projects,
                            &generated.tracked,
                            &NoTools,
                        ),
                        sys,
                        generated,
                        views: Mutex::default(),
                    };
                    let finished = with_keys(
                        sys,
                        &generated.config,
                        &generated.projects,
                        &generated.tracked,
                        &watched,
                        async |runner| runner.run(&selected, &Options::default()).await.unwrap(),
                    )
                    .await;
                    (finished, watched.views.into_inner().unwrap())
                })
                .finished()
                .unwrap();
            let mut ran: BTreeMap<String, usize> = BTreeMap::new();
            for script in started.lock().unwrap().iter() {
                *ran.entry(script.clone()).or_default() += 1;
            }
            assert!(
                ran.values().all(|count| *count == 1),
                "a task runs at most one time in a run: {ran:?}"
            );
            for result in &finished {
                let seen = views.get(&result.task).cloned().unwrap_or_default();
                match &result.state {
                    State::Cached => {
                        assert!(
                            cacheable_by_hand(&generated, &result.task),
                            "{} is not cached by its rule, and was cached",
                            result.task
                        );
                        let view = &seen[0];
                        assert!(
                            passed
                                .get(&result.task)
                                .is_some_and(|views| views.contains(view)),
                            "{} was cached, and what it reads differs from each run that passed:\n{view}",
                            result.task
                        );
                    }
                    State::Ran => {
                        if let [start, end] = seen.as_slice()
                            && start == end
                        {
                            passed
                                .entry(result.task.clone())
                                .or_default()
                                .insert(start.clone());
                        }
                    }
                    State::Failed { .. } | State::Skipped { .. } => {}
                }
            }
        }
    });
}

#[test]
fn a_change_to_a_project_that_a_circle_needs_reaches_each_project_of_the_circle() {
    sim::check(|world| {
        prepare(world);
        let projects = vec![
            project("a", &["b", "z"], vec![task("test", "pass", &[], &[])]),
            project("b", &["c"], vec![task("test", "pass", &[], &[])]),
            project("c", &["a"], vec![task("test", "pass", &[], &[])]),
            project("z", &[], vec![task("test", "pass", &[], &[])]),
        ];
        let files: Vec<String> = ["a/x", "b/x", "c/x", "z/x"].map(str::to_owned).to_vec();
        for file in &files {
            world.files_mut().write(format!("/repo/{file}"), "1");
        }
        let selected = ["a:test", "b:test", "c:test"];
        run_with(world, &config(), &projects, &files, &selected);
        world.files_mut().write("/repo/z/x", "2");
        assert_eq!(
            run_with(world, &config(), &projects, &files, &selected),
            [
                "a:test ran needs b",
                "b:test ran needs c",
                "c:test ran needs a"
            ]
        );
    });
}

/// Runs `selected` of `projects` in `world`, with git tracking `tracked`,
/// and returns each row as `task state reason`.
fn run_tracked(
    world: &mut World,
    projects: &[Project],
    tracked: &[String],
    selected: &[&str],
) -> Vec<String> {
    let config = config();
    let files = files();
    let selected: Vec<TaskName> = selected.iter().map(|name| name.parse().unwrap()).collect();
    world
        .run(async |sys| {
            with_runner(sys, &config, projects, &files, tracked, async |runner| {
                runner.run(&selected, &Options::default()).await.unwrap()
            })
            .await
        })
        .finished()
        .unwrap()
        .iter()
        .map(row)
        .collect()
}

/// `c` with one task, `gen`, that writes `outputs`.
fn generating(outputs: &[&str]) -> Vec<Project> {
    vec![project("c", &[], vec![task("gen", "gen", &[], outputs)])]
}

/// A world where `gen` writes `out/dist/made.txt` and `gen/made.txt`, and
/// `d` holds a tracked file.
fn prepare_gen(world: &mut World) -> Arc<Mutex<Vec<String>>> {
    let files = world.files_mut();
    files.write("/repo/c/index.html", "<h1>");
    files.write("/repo/d/dist/keep.txt", "tracked v1");
    files.write("/outside/secret.txt", "outside secret");
    let started: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = Arc::clone(&started);
    world.process(move |invocation| {
        let script = invocation.script()?.to_owned();
        seen.lock().unwrap().push(script);
        Some(
            Behaviour::exit(0)
                .writes("out/dist/made.txt", "made")
                .writes("gen/made.txt", "made"),
        )
    });
    started
}

#[test]
fn an_output_below_a_link_fails_before_it_runs_and_writes_nothing() {
    sim::check(|world| {
        let started = prepare_gen(world);
        world.files_mut().link("../d", "/repo/c/out");
        let projects = generating(&["out/dist"]);
        let tracked = vec!["c/out".to_owned(), "d/dist/keep.txt".to_owned()];
        assert_eq!(
            run_tracked(world, &projects, &tracked, &["c:gen"]),
            [
                "c:gen failed (c:gen writes out/dist through c/out, a symbolic link\n  fix: make c/out a folder, or remove \"out/dist\" from outputs in [project.c.task.gen])"
            ]
        );
        assert!(started.lock().unwrap().is_empty());
        assert_eq!(
            world.files().read("/repo/d/dist/keep.txt"),
            Some(&b"tracked v1"[..])
        );
        world.files_mut().link("/outside", "/repo/c/gen");
        let projects = generating(&["gen"]);
        assert_eq!(
            run_tracked(world, &projects, &[], &["c:gen"]),
            [
                "c:gen failed (c:gen writes gen through c/gen, a symbolic link\n  fix: make c/gen a folder, or remove \"gen\" from outputs in [project.c.task.gen])"
            ]
        );
        assert!(started.lock().unwrap().is_empty());
    });
}

/// Attack 18 of the fifth review, on a disk that keeps case: `c/Gen/x.txt`
/// is an input of a task whose output is `gen`, so its change changes the
/// key, and the rule of outputs refuses `gen` beside `Gen` before the task
/// runs. No run is ever `cached` over a changed `Gen/x.txt`.
#[test]
fn an_untracked_input_that_differs_from_an_output_only_in_case_is_read_and_refused() {
    let mut world = World::new(5);
    world.files_mut().write("/repo/c/Gen/x.txt", "1");
    let projects = generating(&["gen"]);
    let config = config();
    let files = vec!["c/Gen/x.txt".to_owned()];
    let task = TaskName::new("c", "gen");
    let mut keys = Vec::new();
    let mut rows = Vec::new();
    for content in ["1", "2"] {
        world.files_mut().write("/repo/c/Gen/x.txt", content);
        let (key, row) = world
            .run(async |sys| {
                let reader =
                    Reader::new(sys, Path::new("/repo"), &config, &projects, &[], &NoTools);
                let key = reader
                    .key(TaskNow {
                        task: &task,
                        shard: None,
                        passed: &[],
                        waits: &BTreeMap::new(),
                        files: &files,
                        planned: false,
                    })
                    .await
                    .unwrap()
                    .key;
                let ran = with_runner(sys, &config, &projects, &files, &[], async |runner| {
                    runner
                        .run(std::slice::from_ref(&task), &Options::default())
                        .await
                        .unwrap()
                })
                .await;
                (key, row(&ran[0]))
            })
            .finished()
            .unwrap();
        keys.push(key);
        rows.push(row);
    }
    assert_ne!(keys[0], keys[1], "Gen/x.txt is an input of c:gen");
    for row in rows {
        assert_eq!(
            row,
            "c:gen failed (c:gen writes gen, and c/Gen differs from it only in case or Unicode form\n  fix: rename c/Gen, or write the output as the disk has it in urepo.toml)"
        );
    }
}

#[test]
fn a_link_in_an_output_is_kept_as_a_link_and_one_that_leaves_it_fails_the_task() {
    sim::check(|world| {
        let files = world.files_mut();
        files.write("/repo/c/index.html", "<h1>");
        files.write("/outside/secret.txt", "outside secret");
        world.process(|_| {
            Some(
                Behaviour::exit(0)
                    .writes("gen/made.txt", "made")
                    .links("gen/same.txt", "made.txt"),
            )
        });
        let projects = generating(&["gen"]);
        assert_eq!(
            run_tracked(world, &projects, &[], &["c:gen"]),
            ["c:gen ran first run"]
        );
        world.files_mut().remove("/repo/c/gen");
        assert_eq!(
            run_tracked(world, &projects, &[], &["c:gen"]),
            ["c:gen cached"]
        );
        assert_eq!(
            world
                .files()
                .metadata("/repo/c/gen/same.txt")
                .map(|m| m.kind),
            Some(urepo_sys::Kind::Link)
        );
        world
            .files_mut()
            .link("../../../outside/secret.txt", "/repo/c/gen/secret.txt");
        world.files_mut().write("/repo/c/index.html", "<h2>");
        assert_eq!(
            run_tracked(world, &projects, &[], &["c:gen"]),
            [
                "c:gen failed (c:gen wrote gen/secret.txt, a symbolic link to ../../../outside/secret.txt, which is not in gen\n  fix: make gen/secret.txt a link to a file in gen, or a copy of the file) index.html changed"
            ]
        );
        let files = world.files();
        for path in files.paths().filter(|path| path.starts_with("/cache")) {
            assert_ne!(
                files.read(path),
                Some(&b"outside secret"[..]),
                "{} holds a file from outside the repository",
                path.display()
            );
        }
    });
}

#[test]
fn a_plan_shows_a_task_that_fails_before_it_runs_as_that_failure() {
    sim::check(|world| {
        prepare_gen(world);
        world.files_mut().write("/repo/c/gen/index.html", "tracked");
        let projects = generating(&["gen"]);
        let config = config();
        let files = files();
        let tracked = vec!["c/gen/index.html".to_owned()];
        let planned = world
            .run(async |sys| {
                with_runner(sys, &config, &projects, &files, &tracked, async |runner| {
                    runner
                        .plan(&["c:gen".parse().unwrap()], &Options::default())
                        .await
                        .unwrap()
                })
                .await
            })
            .finished()
            .unwrap();
        assert_eq!(
            planned[0].fails.as_deref(),
            Some(
                "c:gen writes gen, which holds c/gen/index.html, a file that git tracks\n  fix: remove \"gen\" from outputs in [project.c.task.gen], or git rm --cached c/gen/index.html"
            )
        );
    });
}

/// Every entry of the world outside `/cache` and outside the folders of
/// `outputs` of `c`, with what it holds.
fn outside_the_outputs(world: &mut World, outputs: &[String]) -> BTreeMap<PathBuf, String> {
    let files = world.files();
    files
        .paths()
        .filter(|path| !path.starts_with("/cache") && !path.starts_with(HOME))
        .filter(|path| {
            !outputs
                .iter()
                .any(|output| path.starts_with(Path::new("/repo/c").join(output)))
        })
        .map(|path| {
            let held = match files.metadata(path).map(|metadata| metadata.kind) {
                Some(urepo_sys::Kind::File) => {
                    String::from_utf8_lossy(files.read(path).unwrap_or_default()).into_owned()
                }
                kind => format!("{kind:?}"),
            };
            (path.to_path_buf(), held)
        })
        .collect()
}

#[test]
fn a_save_and_a_restore_touch_nothing_outside_the_outputs() {
    sim::check(|world| {
        let mut numbers = Numbers(world.seed());
        let started = prepare_gen(world);
        let all = ["out/dist", "gen", "gen/sub"];
        let outputs: Vec<String> = vec![all[numbers.below(all.len())].to_owned()];
        let targets = ["../d", "/outside", "real", "../d/dist", "../../outside"];
        world.files_mut().create_folder("/repo/c/real");
        for name in ["out", "gen", "out/dist", "gen/sub"] {
            if numbers.chance(25) {
                let target = targets[numbers.below(targets.len())];
                let path = Path::new("/repo/c").join(name);
                if world.files().metadata(&path).is_none()
                    && world
                        .files()
                        .metadata(path.parent().unwrap())
                        .is_none_or(|metadata| metadata.kind == urepo_sys::Kind::Folder)
                {
                    world.files_mut().link(target, path);
                }
            }
        }
        let inner = [
            "made.txt",
            "../made.txt",
            "../../d/dist/keep.txt",
            "/outside/secret.txt",
        ];
        if numbers.chance(50)
            && world
                .files()
                .metadata("/repo/c/gen")
                .is_none_or(|metadata| metadata.kind == urepo_sys::Kind::Folder)
        {
            world
                .files_mut()
                .link(inner[numbers.below(inner.len())], "/repo/c/gen/link.txt");
        }
        let mut tracked = vec!["c/index.html".to_owned(), "d/dist/keep.txt".to_owned()];
        if numbers.chance(30) {
            tracked.push("c/gen/made.txt".to_owned());
        }
        let written: Vec<&str> = outputs.iter().map(String::as_str).collect();
        let projects = generating(&written);
        for round in 0..3 {
            let before = outside_the_outputs(world, &outputs);
            let rows = run_tracked(world, &projects, &tracked, &["c:gen"]);
            let after = outside_the_outputs(world, &outputs);
            let ran = !std::mem::take(&mut *started.lock().unwrap()).is_empty();
            // A task that ran writes where its command writes. urepo writes
            // nothing outside the outputs when it refuses or puts back.
            if !ran {
                assert_eq!(before, after, "round {round} {rows:?}");
            }
            if numbers.chance(50) {
                world.files_mut().remove("/repo/c/gen");
            }
            world
                .files_mut()
                .write("/outside/secret.txt", format!("outside {round}"));
            world
                .files_mut()
                .write("/repo/d/dist/keep.txt", format!("tracked {round}"));
        }
        let files = world.files();
        for path in files
            .paths()
            .filter(|path| path.starts_with("/cache/tasks"))
        {
            let held = files.read(path).unwrap_or_default();
            let text = String::from_utf8_lossy(held);
            assert!(
                !text.contains("outside") && !text.contains("tracked"),
                "{} holds a file from outside the outputs: {text}",
                path.display()
            );
        }
    });
}

/// The forms of an output that the generated tasks of `c` write: odd ways
/// to write one path, a case variant, a folder that holds a tracked file, a
/// nested project, a path below a place where a link can be, and a name in
/// Unicode form C.
const FORMS: [&str; 13] = [
    "gen",
    "./gen",
    "gen/.",
    "gen//x",
    "Gen",
    "src",
    "./src",
    "src/.",
    "Src",
    "sub",
    "sub/dist",
    "out/dist",
    "caf\u{e9}",
];

/// The places where a generated person adds, writes, or removes a file,
/// in an output and outside, with a name in Unicode form D.
const PLACES: [&str; 12] = [
    "c/gen/made.txt",
    "c/gen/mine.txt",
    "c/gen/x/made.txt",
    "c/Gen/made.txt",
    "c/src/app.js",
    "c/src/local.env",
    "c/src/made.txt",
    "c/sub/work.txt",
    "c/out/dist/made.txt",
    "c/cafe\u{301}/made.txt",
    "c/caf\u{e9}/mine.txt",
    "d/dist/keep.txt",
];

/// One entry of the tree, as a step of the property test sees it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Seen {
    File(String),
    Link(PathBuf),
    Folder,
}

/// Every entry of the world outside `/cache`, read with no link followed.
fn seen(world: &mut World) -> BTreeMap<PathBuf, Seen> {
    let files = world.files();
    files
        .paths()
        .filter(|path| !path.starts_with("/cache") && !path.starts_with(HOME))
        .map(|path| {
            let entry = match files.metadata(path).map(|metadata| metadata.kind) {
                Some(urepo_sys::Kind::Link) => {
                    Seen::Link(files.link_target(path).unwrap_or(Path::new("")).to_owned())
                }
                Some(urepo_sys::Kind::File) => Seen::File(
                    String::from_utf8_lossy(files.read(path).unwrap_or_default()).into_owned(),
                ),
                _ => Seen::Folder,
            };
            (path.to_path_buf(), entry)
        })
        .collect()
}

/// The names of `form` joined with `/`, with no `.` and no empty name, as
/// the test reads a path. It asks no code of urepo.
fn names(form: &str) -> String {
    form.split('/')
        .filter(|name| !name.is_empty() && *name != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// How many times the generated scenarios met each case, so the test can
/// say that it covers them.
#[derive(Debug, Default)]
struct Met {
    foreign: usize,
    link: usize,
    tracked: usize,
    project: usize,
    alias: usize,
    restored: usize,
    folded: usize,
    edited: usize,
    renamed: usize,
}

/// What the oracle of the property test knows by itself: each content that
/// a task command wrote at each path, and each content that the person
/// wrote, moved, or linked at each path. Contents are unique: `task:<n>`,
/// `user:<step>`, and `outside:...`.
#[derive(Default)]
struct Writers {
    task: BTreeMap<PathBuf, BTreeSet<Seen>>,
    user: BTreeMap<PathBuf, BTreeSet<Seen>>,
}

/// The rule of outputs over generated trees and steps: tracked, ignored,
/// and untracked files, links, case variants, names in two Unicode forms,
/// a nested project, and outputs in odd forms, with random runs and with a
/// person who adds files in outputs, edits and deletes output files,
/// replaces folders by links, and renames by case. After every run, urepo
/// changed or removed no file unless a task command wrote that content at
/// that path, it made nothing outside the outputs and nothing that a task
/// command did not write, and the cache holds no file of the person.
#[test]
fn urepo_changes_no_file_that_it_did_not_write_over_generated_trees_and_steps() {
    let met = Arc::new(Mutex::new(Met::default()));
    let counted = Arc::clone(&met);
    sim::check(move |world| {
        let mut numbers = Numbers(world.seed());
        let folded = numbers.chance(40);
        if folded {
            world.files_mut().fold_case();
            counted.lock().unwrap().folded += 1;
        }
        let fold = move |path: &Path| {
            if folded {
                PathBuf::from(path.to_string_lossy().to_lowercase())
            } else {
                path.to_path_buf()
            }
        };
        let writers = Arc::new(Mutex::new(Writers::default()));
        let fresh: Arc<Mutex<BTreeSet<(PathBuf, Seen)>>> = Arc::default();
        let made = Arc::new(Mutex::new(0_u64));
        {
            let (writers, fresh, made) =
                (Arc::clone(&writers), Arc::clone(&fresh), Arc::clone(&made));
            world.process(move |invocation| {
                let script = invocation.script()?.to_owned();
                let output = names(script.strip_prefix("gen ")?);
                let mut count = made.lock().unwrap();
                *count += 1;
                let other = if count.is_multiple_of(2) {
                    "a.txt"
                } else {
                    "b.txt"
                };
                let content = format!("task:{count}");
                for name in ["made.txt", other] {
                    let path = fold(&invocation.folder().join(&output).join(name));
                    let seen = Seen::File(content.clone());
                    writers
                        .lock()
                        .unwrap()
                        .task
                        .entry(path.clone())
                        .or_default()
                        .insert(seen.clone());
                    fresh.lock().unwrap().insert((path, seen));
                }
                Some(
                    Behaviour::exit(0)
                        .writes(format!("{output}/made.txt"), content.clone())
                        .writes(format!("{output}/{other}"), content),
                )
            });
        }
        let files = world.files_mut();
        files.write("/repo/c/index.txt", "outside:input:0");
        files.write("/repo/c/src/app.js", "outside:tracked");
        files.write("/repo/c/src/local.env", "outside:ignored");
        files.write("/repo/c/sub/work.txt", "outside:sub");
        files.write("/repo/d/dist/keep.txt", "outside:d");
        files.write("/outside/secret.txt", "outside:secret");
        files.create_folder("/repo/c/out");
        let mut tracked = vec![
            "c/index.txt".to_owned(),
            "c/src/app.js".to_owned(),
            "d/dist/keep.txt".to_owned(),
        ];
        if numbers.chance(50) {
            tracked.push("c/sub/work.txt".to_owned());
        }
        let lower = |text: &str| text.to_lowercase();
        let mut forms: Vec<&str> = Vec::new();
        for _ in 0..3 {
            let form = FORMS[numbers.below(FORMS.len())];
            let overlaps = forms.iter().any(|chosen| {
                let (one, two) = (lower(&names(chosen)), lower(&names(form)));
                one == two
                    || one.starts_with(&format!("{two}/"))
                    || two.starts_with(&format!("{one}/"))
            });
            if !overlaps {
                forms.push(form);
            }
        }
        let tasks: Vec<Task> = forms
            .iter()
            .enumerate()
            .map(|(index, form)| task(&format!("t{index}"), &format!("gen {form}"), &[], &[form]))
            .collect();
        let mut c = project("c", &[], tasks);
        c.workspace = own_workspace("c");
        let mut sub = project("sub", &[], Vec::new());
        sub.path = "c/sub".to_owned();
        let projects = vec![c, sub, project("d", &[], Vec::new())];
        let tasks: Vec<TaskName> = (0..forms.len())
            .map(|index| TaskName::new("c", format!("t{index}")))
            .collect();
        let inputs: Vec<String> = ["c/index.txt", "c/src/app.js", "c/sub/work.txt"]
            .map(str::to_owned)
            .to_vec();
        let config = config();
        let in_output = |path: &Path| {
            forms
                .iter()
                .any(|form| fold(path).starts_with(fold(&Path::new("/repo/c").join(names(form)))))
        };
        let user = |writers: &Mutex<Writers>, path: &Path, seen: Seen| {
            writers
                .lock()
                .unwrap()
                .user
                .entry(fold(path))
                .or_default()
                .insert(seen);
        };
        for step in 0..16 {
            match numbers.below(9) {
                0..=2 => {
                    let selected: Vec<TaskName> = tasks
                        .iter()
                        .filter(|_| numbers.chance(70))
                        .cloned()
                        .collect();
                    if selected.is_empty() {
                        continue;
                    }
                    let before = seen(world);
                    fresh.lock().unwrap().clear();
                    let finished: Vec<Finished> = world
                        .run(async |sys| {
                            with_runner(
                                sys,
                                &config,
                                &projects,
                                &inputs,
                                &tracked,
                                async |runner| {
                                    runner.run(&selected, &Options::default()).await.unwrap()
                                },
                            )
                            .await
                        })
                        .finished()
                        .unwrap();
                    let after = seen(world);
                    let writers = writers.lock().unwrap();
                    let fresh = fresh.lock().unwrap();
                    let by =
                        |set: &BTreeMap<PathBuf, BTreeSet<Seen>>, path: &Path, entry: &Seen| {
                            set.get(&fold(path))
                                .is_some_and(|known| known.contains(entry))
                        };
                    let paths: BTreeSet<&PathBuf> = before.keys().chain(after.keys()).collect();
                    for path in paths {
                        let (was, is) = (before.get(path), after.get(path));
                        if was == is
                            || is.is_some_and(|is| fresh.contains(&(fold(path), is.clone())))
                        {
                            continue;
                        }
                        if let Some(old) = was.filter(|old| **old != Seen::Folder) {
                            assert!(
                                by(&writers.task, path, old) && !by(&writers.user, path, old),
                                "step {step}: urepo changed {}, which it did not write: {old:?} to {is:?}, forms {forms:?}",
                                path.display()
                            );
                        }
                        if let Some(new) = is.filter(|new| **new != Seen::Folder) {
                            assert!(
                                in_output(path) && by(&writers.task, path, new),
                                "step {step}: urepo made {} with {new:?}, which no task wrote there, forms {forms:?}",
                                path.display()
                            );
                        }
                    }
                    drop((writers, fresh));
                    let mut tally = counted.lock().unwrap();
                    for finished in &finished {
                        let text = row(finished);
                        tally.restored += usize::from(finished.state == State::Cached);
                        tally.foreign += usize::from(text.ends_with("is not from this task"));
                        tally.link += usize::from(text.contains("a symbolic link"));
                        tally.tracked += usize::from(text.contains("a file that git tracks"));
                        tally.project += usize::from(text.contains("another project"));
                        tally.alias += usize::from(text.contains("only in case or Unicode form"));
                    }
                    drop(tally);
                    let files = world.files();
                    for path in files.paths().filter(|path| path.starts_with("/cache")) {
                        let held = String::from_utf8_lossy(files.read(path).unwrap_or_default())
                            .into_owned();
                        assert!(
                            !held.starts_with("outside:") && !held.starts_with("user:"),
                            "step {step}: the cache holds {held} at {}",
                            path.display()
                        );
                    }
                }
                3 => {
                    let input = format!("outside:input:{}", numbers.below(3));
                    world.files_mut().write("/repo/c/index.txt", input);
                }
                4 => {
                    let place = Path::new("/repo").join(PLACES[numbers.below(PLACES.len())]);
                    let walkable = place.parent().unwrap().ancestors().all(|folder| {
                        world
                            .files()
                            .metadata(folder)
                            .is_none_or(|metadata| metadata.kind == urepo_sys::Kind::Folder)
                    });
                    if numbers.chance(30) {
                        world.files_mut().remove(&place);
                    } else if walkable {
                        let text = format!("user:{step}");
                        world.files_mut().write(&place, text.clone());
                        user(&writers, &place, Seen::File(text));
                    }
                }
                5 | 6 => {
                    let outputs: Vec<PathBuf> = seen(world)
                        .into_iter()
                        .filter(|(path, entry)| matches!(entry, Seen::File(_)) && in_output(path))
                        .map(|(path, _)| path)
                        .collect();
                    if outputs.is_empty() {
                        continue;
                    }
                    let path = &outputs[numbers.below(outputs.len())];
                    if numbers.chance(50) {
                        let text = format!("user:{step}");
                        world.files_mut().write(path, text.clone());
                        user(&writers, path, Seen::File(text));
                        counted.lock().unwrap().edited += 1;
                    } else {
                        world.files_mut().remove(path);
                    }
                }
                7 => {
                    let place =
                        ["/repo/c/out", "/repo/c/gen", "/repo/c/src/link.txt"][numbers.below(3)];
                    let target = ["../d", "/outside", "../../d/dist/keep.txt"][numbers.below(3)];
                    match world.files().metadata(place).map(|metadata| metadata.kind) {
                        Some(urepo_sys::Kind::Link) => {
                            world.files_mut().remove(place);
                            world.files_mut().create_folder(place);
                        }
                        Some(urepo_sys::Kind::Folder) if place != "/repo/c/src/link.txt" => {
                            world.files_mut().remove(place);
                            world.files_mut().link(target, place);
                            user(
                                &writers,
                                Path::new(place),
                                Seen::Link(PathBuf::from(target)),
                            );
                        }
                        None => {
                            world.files_mut().link(target, place);
                            user(
                                &writers,
                                Path::new(place),
                                Seen::Link(PathBuf::from(target)),
                            );
                        }
                        _ => {}
                    }
                }
                _ => {
                    if folded {
                        continue;
                    }
                    let tree = seen(world);
                    let names: Vec<&PathBuf> = tree
                        .keys()
                        .filter(|path| path.starts_with("/repo/c") && in_output(path))
                        .collect();
                    if names.is_empty() {
                        continue;
                    }
                    let from = names[numbers.below(names.len())].clone();
                    let name = from.file_name().unwrap().to_string_lossy().into_owned();
                    let mut letters = name.chars();
                    let first = letters.next().unwrap();
                    let flipped: String = if first.is_lowercase() {
                        first.to_uppercase().chain(letters).collect()
                    } else {
                        first.to_lowercase().chain(letters).collect()
                    };
                    let to = from.with_file_name(flipped);
                    if to == from || tree.contains_key(&to) {
                        continue;
                    }
                    let moved: Vec<(PathBuf, Seen)> = tree
                        .iter()
                        .filter(|(path, _)| path.starts_with(&from))
                        .map(|(path, entry)| {
                            (to.join(path.strip_prefix(&from).unwrap()), entry.clone())
                        })
                        .collect();
                    world.files_mut().remove(&from);
                    for (path, entry) in moved {
                        match &entry {
                            Seen::File(text) => world.files_mut().write(&path, text.clone()),
                            Seen::Link(target) => world.files_mut().link(target, &path),
                            Seen::Folder => world.files_mut().create_folder(&path),
                        }
                        if entry != Seen::Folder {
                            user(&writers, &path, entry);
                        }
                    }
                    counted.lock().unwrap().renamed += 1;
                }
            }
        }
    });
    let met = met.lock().unwrap();
    assert!(
        met.foreign > 0
            && met.link > 0
            && met.tracked > 0
            && met.project > 0
            && met.alias > 0
            && met.restored > 0
            && met.folded > 0
            && met.edited > 0
            && met.renamed > 0,
        "{met:?}"
    );
}

// What a task reads at the moment that it starts, and the rest of the run.

/// A repository of the tests below: the file, the projects, and the files
/// that git tracks.
struct Setup {
    config: Config,
    projects: Vec<Project>,
    tracked: Vec<String>,
}

impl Setup {
    fn of(projects: Vec<Project>) -> Self {
        Self {
            config: config(),
            projects,
            tracked: Vec::new(),
        }
    }

    /// Runs `selected` with `options`, and returns each row as `task state
    /// reason`, with the shard after the task.
    fn run(&self, world: &mut World, selected: &[&str], options: &Options) -> Vec<String> {
        let selected: Vec<TaskName> = selected.iter().map(|name| name.parse().unwrap()).collect();
        let finished = world
            .run(async |sys| {
                with_runner(
                    sys,
                    &self.config,
                    &self.projects,
                    &[],
                    &self.tracked,
                    async |runner| runner.run(&selected, options).await.unwrap(),
                )
                .await
            })
            .finished()
            .unwrap();
        finished
            .iter()
            .map(|finished| match finished.shard {
                Some(shard) => row(finished).replacen(' ', &format!(" {shard} "), 1),
                None => row(finished),
            })
            .collect()
    }

    fn go(&self, world: &mut World, selected: &[&str]) -> Vec<String> {
        self.run(world, selected, &Options::default())
    }
}

/// A world where a command `fmt` turns `bad` into `good` in `src.txt`, a
/// command `gen` writes `gen.txt`, and a command `check` passes only when
/// `src.txt` is `good` and `gen.txt` is there. Every other command passes.
fn formatting(world: &mut World) {
    world.process(|invocation| {
        let script = invocation.script()?.to_owned();
        Some(match script.as_str() {
            "fmt" => {
                let text = String::from_utf8_lossy(invocation.read("src.txt").unwrap_or_default())
                    .replace("bad", "good");
                Behaviour::exit(0).writes("src.txt", text)
            }
            "gen" => Behaviour::exit(0).writes("gen.txt", "ok"),
            "check" => {
                let good = invocation.read("src.txt") == Some(&b"good"[..]);
                let made = invocation.read("gen.txt").is_some();
                Behaviour::exit(if good && made { 0 } else { 1 })
            }
            _ => Behaviour::exit(0),
        })
    });
}

/// KEYS-1: a task that changes a file that it reads keeps no result of that
/// run, and a task that waits for it is keyed after it ran. So a later tree
/// like the first one is never `cached`.
#[test]
fn a_task_that_changes_what_it_reads_keeps_no_result_of_that_run() {
    sim::check(|world| {
        formatting(world);
        world.files_mut().write("/repo/a/src.txt", "bad");
        let mut setup = Setup::of(vec![project(
            "a",
            &[],
            vec![
                task("fmt", "fmt", &[], &[]),
                task("gen", "gen", &[], &[]),
                task("test", "check", &["fmt", "gen"], &[]),
            ],
        )]);
        setup.config.check = vec!["test".to_owned()];
        assert_eq!(
            setup.go(world, &["a:test"]),
            [
                "a:fmt ran first run",
                "a:gen ran first run",
                "a:test ran first run"
            ]
        );
        assert_eq!(
            setup.go(world, &["a:test"]),
            [
                "a:fmt ran gen.txt changed",
                "a:gen ran gen.txt changed",
                "a:test ran after a:fmt"
            ]
        );
        assert_eq!(
            setup.go(world, &["a:test"]),
            ["a:fmt cached", "a:gen cached", "a:test cached"]
        );
        world.files_mut().write("/repo/a/src.txt", "bad");
        world.files_mut().remove("/repo/a/gen.txt");
        assert_eq!(
            setup.go(world, &["a:test"]),
            [
                "a:fmt ran gen.txt changed",
                "a:gen ran gen.txt changed",
                "a:test cached"
            ],
            "the tasks that change the files run, and a:test then reads what it read before"
        );
        assert_eq!(world.files().read("/repo/a/src.txt"), Some(&b"good"[..]));
        assert!(world.files().read("/repo/a/gen.txt").is_some());
    });
}

/// KEYS-2: the files in a submodule or a repository inside the project are
/// read as files.
#[test]
fn a_repository_inside_a_project_is_read_as_its_files() {
    sim::check(|world| {
        prepare(world);
        world.files_mut().write("/repo/a/vendor/.git/HEAD", "1");
        world.files_mut().write("/repo/a/vendor/lib.txt", "v1");
        let setup = Setup::of(vec![project(
            "a",
            &[],
            vec![task("test", "pass", &[], &[])],
        )]);
        setup.go(world, &["a:test"]);
        assert_eq!(setup.go(world, &["a:test"]), ["a:test cached"]);
        world.files_mut().write("/repo/a/vendor/lib.txt", "v2");
        assert_eq!(
            setup.go(world, &["a:test"]),
            ["a:test ran vendor/lib.txt changed"]
        );
        world.files_mut().write("/repo/a/vendor/.git/HEAD", "2");
        assert_eq!(setup.go(world, &["a:test"]), ["a:test cached"]);
    });
}

/// KEYS-3 and KEYS-10: the key reads the value that the task gets. A value
/// of `[env]` wins over the shell, and the variables of the machine, of
/// `passthrough`, and of `secrets` are not read.
#[test]
fn the_key_reads_each_variable_as_the_task_gets_it() {
    sim::check(|world| {
        prepare(world);
        let mut test = task("test", "pass", &[], &[]);
        test.env = vec!["X".to_owned()];
        test.secrets = vec!["TOKEN".to_owned()];
        let mut setup = Setup::of(vec![project("a", &[], vec![test])]);
        setup.config.env.insert("X".to_owned(), "1".to_owned());
        setup.config.passthrough = vec!["CI".to_owned()];
        world.set_variable("X", "shell");
        setup.go(world, &["a:test"]);
        for (name, value) in [
            ("X", "other"),
            ("HOME", "/h"),
            ("LANG", "C"),
            ("TERM", "x"),
            ("TOKEN", "t"),
            ("CI", "1"),
        ] {
            world.set_variable(name, value);
            assert_eq!(setup.go(world, &["a:test"]), ["a:test cached"], "{name}");
        }
        setup.config.env.insert("X".to_owned(), "2".to_owned());
        assert_eq!(setup.go(world, &["a:test"]), ["a:test ran X changed"]);
        setup
            .config
            .env
            .insert("PATH".to_owned(), "/bin:/sbin".to_owned());
        assert_eq!(setup.go(world, &["a:test"]), ["a:test ran PATH changed"]);
    });
}

/// KEYS-4: a file that git tracks stays an input of every task, also in an
/// output of another task of its project.
#[test]
fn a_tracked_file_in_an_output_of_another_task_is_read() {
    sim::check(|world| {
        prepare(world);
        world.files_mut().write("/repo/a/src/x.py", "good");
        let mut setup = Setup::of(vec![project(
            "a",
            &[],
            vec![
                task("gen", "gen", &[], &["src"]),
                task("test", "pass", &[], &[]),
            ],
        )]);
        setup.tracked = vec!["a/src/x.py".to_owned()];
        setup.go(world, &["a:test"]);
        world.files_mut().write("/repo/a/src/x.py", "bad");
        assert_eq!(
            setup.go(world, &["a:test"]),
            ["a:test ran src/x.py changed"]
        );
    });
}

/// KEYS-6: each file at the top of the folder of a workspace is read by
/// each of its projects, but `urepo.toml`. The lockfile counts through the
/// locked packages of the project.
#[test]
fn a_file_at_the_top_of_a_workspace_is_read_by_its_projects() {
    sim::check(|world| {
        prepare(world);
        for (file, text) in [
            ("/repo/ruff.toml", "1"),
            ("/repo/uv.lock", "1"),
            ("/repo/urepo.toml", "1"),
            ("/repo/a/app.py", "1"),
        ] {
            world.files_mut().write(file, text);
        }
        let mut a = project("a", &[], vec![task("test", "pass", &[], &[])]);
        a.workspace = Workspace {
            path: ".".to_owned(),
            files: vec!["uv.lock".to_owned()],
            lockfile: Some("uv.lock".to_owned()),
            ..Workspace::default()
        };
        a.locked = Some("a 1".to_owned());
        let setup = Setup::of(vec![a]);
        setup.go(world, &["a:test"]);
        world.files_mut().write("/repo/ruff.toml", "2");
        assert_eq!(
            setup.go(world, &["a:test"]),
            ["a:test ran ruff.toml changed"]
        );
        world.files_mut().write("/repo/uv.lock", "2");
        world.files_mut().write("/repo/urepo.toml", "2");
        assert_eq!(setup.go(world, &["a:test"]), ["a:test cached"]);
    });
}

/// KEYS-9: a project reads the files of a project inside its folder.
#[test]
fn a_project_reads_the_files_of_a_project_inside_it() {
    sim::check(|world| {
        prepare(world);
        world.files_mut().write("/repo/libs/m/test_m.py", "1");
        let mut root = project("acme", &[], vec![task("test", "pass", &[], &[])]);
        root.path = ".".to_owned();
        root.workspace = own_workspace(".");
        let mut inner = project("m", &[], vec![task("test", "pass", &[], &[])]);
        inner.path = "libs/m".to_owned();
        inner.workspace = own_workspace("libs/m");
        let setup = Setup::of(vec![root, inner]);
        setup.go(world, &["acme:test", "m:test"]);
        world.files_mut().write("/repo/libs/m/test_m.py", "2");
        assert_eq!(
            setup.go(world, &["acme:test", "m:test"]),
            [
                "acme:test ran libs/m/test_m.py changed",
                "m:test ran test_m.py changed"
            ]
        );
    });
}

/// `inputs` adds a file that git ignores, and leaves out a file with `!`.
#[test]
fn inputs_add_and_leave_out_files() {
    sim::check(|world| {
        prepare(world);
        world.files_mut().write("/repo/a/notes.md", "1");
        world.files_mut().write("/repo/shared/s.txt", "1");
        let mut test = task("test", "pass", &[], &[]);
        test.inputs = vec!["!notes.md".to_owned(), "../shared".to_owned()];
        let setup = Setup::of(vec![project("a", &[], vec![test])]);
        let listed = vec!["a/app.py".to_owned(), "a/notes.md".to_owned()];
        let run = |world: &mut World| {
            let selected = ["a:test".parse::<TaskName>().unwrap()];
            world
                .run(async |sys| {
                    with_runner(
                        sys,
                        &setup.config,
                        &setup.projects,
                        &listed,
                        &[],
                        async |runner| runner.run(&selected, &Options::default()).await.unwrap(),
                    )
                    .await
                })
                .finished()
                .unwrap()
                .iter()
                .map(row)
                .collect::<Vec<_>>()
        };
        run(world);
        world.files_mut().write("/repo/a/notes.md", "2");
        assert_eq!(run(world), ["a:test cached"]);
        world.files_mut().write("/repo/shared/s.txt", "2");
        assert_eq!(run(world), ["a:test ran ../shared/s.txt changed"]);
    });
}

/// KEYS-7: a link of a manifest to a folder that is no project adds its
/// files to what each task of the project reads.
#[test]
fn a_link_to_a_folder_that_is_no_project_reads_its_files() {
    sim::check(|world| {
        prepare(world);
        world.files_mut().write("/repo/e/e.py", "1");
        let mut a = project("a", &[], vec![task("test", "pass", &[], &[])]);
        a.needs.push(Link {
            project: "e/".to_owned(),
            from: "a/pyproject.toml".to_owned(),
            only_tests: false,
        });
        let setup = Setup::of(vec![a]);
        setup.go(world, &["a:test"]);
        world.files_mut().write("/repo/e/e.py", "2");
        assert_eq!(
            setup.go(world, &["a:test"]),
            ["a:test ran ../e/e.py changed"]
        );
    });
}

/// KEYS-17: every key of a task is part of what it reads.
#[test]
fn each_key_of_a_task_reruns_it() {
    sim::check(|world| {
        prepare(world);
        let mut setup = Setup::of(vec![project(
            "a",
            &[],
            vec![task("test", "pass", &[], &[])],
        )]);
        setup.go(world, &["a:test"]);
        setup.projects[0].tasks[0].runner = Some("big".to_owned());
        assert_eq!(setup.go(world, &["a:test"]), ["a:test ran runner changed"]);
        setup.projects[0].tasks[0].retries = 1;
        assert_eq!(setup.go(world, &["a:test"]), ["a:test ran retries changed"]);
    });
}

/// KEYS-12: a run that restores a task notes what it read, so the next
/// reason names what changed since then.
#[test]
fn a_cached_task_notes_what_it_read() {
    sim::check(|world| {
        prepare(world);
        let setup = Setup::of(vec![project(
            "d",
            &[],
            vec![task("test", "pass", &[], &[])],
        )]);
        world.files_mut().write("/repo/d/prices.py", "1");
        setup.go(world, &["d:test"]);
        world.files_mut().write("/repo/d/new.py", "1");
        setup.go(world, &["d:test"]);
        world.files_mut().remove("/repo/d/new.py");
        assert_eq!(setup.go(world, &["d:test"]), ["d:test cached"]);
        world.files_mut().write("/repo/d/prices.py", "2");
        assert_eq!(
            setup.go(world, &["d:test"]),
            ["d:test ran prices.py changed"]
        );
    });
}

/// `--all` runs cached tasks too, and the words after `--` reach the
/// command of each task that was named, and change its key.
#[test]
fn all_and_the_words_after_two_dashes() {
    sim::check(|world| {
        let started = prepare(world);
        let setup = Setup::of(projects("pass"));
        setup.go(world, &["a:test"]);
        let all = Options {
            all: true,
            ..Options::default()
        };
        assert_eq!(
            setup.run(world, &["a:test"], &all),
            ["d:test ran --all", "a:test ran --all"]
        );
        started.lock().unwrap().clear();
        let passed = Options {
            passed: vec!["-k".to_owned(), "tax".to_owned()],
            ..Options::default()
        };
        assert_eq!(
            setup.run(world, &["a:test"], &passed),
            ["a:test ran command changed", "d:test cached"]
        );
        assert_eq!(*started.lock().unwrap(), ["pass '-k' 'tax' in /repo/a"]);
    });
}

/// A task with `shards` runs each shard as its own row, with its shard in
/// `UREPO_SHARD`. With `UREPO_SHARD` set for urepo, only that shard runs.
#[test]
fn each_shard_is_a_row_and_gets_its_shard() {
    sim::check(|world| {
        let shards: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen = Arc::clone(&shards);
        world.process(move |invocation| {
            seen.lock().unwrap().push(
                invocation
                    .variable("UREPO_SHARD")
                    .unwrap_or("none")
                    .to_owned(),
            );
            Some(Behaviour::exit(0))
        });
        let mut test = task("test", "pass", &[], &[]);
        test.shards = 2;
        let setup = Setup::of(vec![project("a", &[], vec![test])]);
        assert_eq!(
            setup.go(world, &["a:test"]),
            ["a:test 1/2 ran first run", "a:test 2/2 ran first run"]
        );
        assert_eq!(
            setup.go(world, &["a:test"]),
            ["a:test 1/2 cached", "a:test 2/2 cached"]
        );
        world.set_variable("UREPO_SHARD", "2/2");
        world.files_mut().write("/repo/a/x.py", "1");
        assert_eq!(
            setup.go(world, &["a:test"]),
            ["a:test 2/2 ran x.py changed"]
        );
        let mut seen = shards.lock().unwrap().clone();
        seen.sort();
        assert_eq!(seen, ["1/2", "2/2", "2/2"]);
    });
}

/// A task with `retries` runs again when it fails, and the row says which
/// retry passed.
#[test]
fn a_task_that_passes_on_a_retry_says_so() {
    sim::check(|world| {
        let runs = Arc::new(Mutex::new(0));
        let counted = Arc::clone(&runs);
        world.process(move |_| {
            let mut runs = counted.lock().unwrap();
            *runs += 1;
            Some(Behaviour::exit(if *runs == 1 { 1 } else { 0 }))
        });
        let mut test = task("test", "pass", &[], &[]);
        test.retries = 2;
        let setup = Setup::of(vec![project("a", &[], vec![test])]);
        let finished = world
            .run(async |sys| {
                with_runner(
                    sys,
                    &setup.config,
                    &setup.projects,
                    &[],
                    &[],
                    async |runner| {
                        runner
                            .run(&["a:test".parse().unwrap()], &Options::default())
                            .await
                            .unwrap()
                    },
                )
                .await
            })
            .finished()
            .unwrap();
        assert_eq!(finished[0].state, State::Ran);
        assert_eq!(finished[0].retry, Some(1));
    });
}

/// The tasks of one name of the projects of one workspace that `together`
/// marks run in one process in the folder of the workspace, with one row
/// for each project.
#[test]
fn the_projects_of_a_workspace_run_their_task_together() {
    sim::check(|world| {
        let started = prepare(world);
        let crate_of = |name: &str, needs: &[&str]| {
            let mut test = task("test", &format!("cargo test -p {name}"), &["^test"], &[]);
            test.together = Some(urepo_api::Together {
                run: vec!["cargo test {each}".to_owned()],
                each: format!("-p {name}"),
                failed: None,
            });
            let mut found = project(name, needs, vec![test]);
            found.path = format!("ws/{name}");
            found.lang = "rust".to_owned();
            found.workspace = own_workspace("ws");
            found
        };
        let setup = Setup::of(vec![crate_of("a", &["b"]), crate_of("b", &[])]);
        assert_eq!(
            setup.go(world, &["a:test", "b:test"]),
            ["b:test ran first run", "a:test ran first run"]
        );
        assert_eq!(
            *started.lock().unwrap(),
            ["cargo test -p b -p a in /repo/ws"]
        );
    });
}

/// The whole output of each task is kept in its log.
#[test]
fn the_log_of_each_task_is_kept() {
    sim::check(|world| {
        world.process(|_| Some(Behaviour::exit(0).stdout("line one\nline two\n")));
        let setup = Setup::of(vec![project(
            "a",
            &[],
            vec![task("test", "pass", &[], &[])],
        )]);
        let log = world
            .run(async |sys| {
                with_runner(
                    sys,
                    &setup.config,
                    &setup.projects,
                    &[],
                    &[],
                    async |runner| {
                        let task: TaskName = "a:test".parse().unwrap();
                        runner
                            .run(std::slice::from_ref(&task), &Options::default())
                            .await
                            .unwrap();
                        runner.log(&crate::task::run::Row { task, shard: None })
                    },
                )
                .await
            })
            .finished()
            .unwrap();
        assert_eq!(world.files().read(&log), Some(&b"line one\nline two\n"[..]));
    });
}

/// FILES-6: a signal stops every task, keeps nothing of them, and ends the
/// run with an error.
#[test]
fn a_signal_stops_the_run_and_keeps_nothing() {
    sim::check(|world| {
        world.process(|_| Some(Behaviour::exit(0).lasting(std::time::Duration::from_secs(60))));
        world.signal_after(
            std::time::Duration::from_secs(1),
            urepo_sys::Signal::Interrupt,
        );
        let setup = Setup::of(vec![project(
            "a",
            &[],
            vec![task("test", "pass", &[], &[])],
        )]);
        let stopped = world
            .run(async |sys| {
                with_runner(
                    sys,
                    &setup.config,
                    &setup.projects,
                    &[],
                    &[],
                    async |runner| {
                        runner
                            .run(&["a:test".parse().unwrap()], &Options::default())
                            .await
                            .err()
                    },
                )
                .await
            })
            .finished()
            .unwrap();
        assert!(
            matches!(
                stopped,
                Some(crate::task::run::TaskError::Stopped(
                    urepo_sys::Signal::Interrupt
                ))
            ),
            "{stopped:?}"
        );
        assert_eq!(
            setup.go(world, &["a:test"]),
            ["a:test ran first run"],
            "the stopped run kept no result and noted nothing"
        );
    });
}

/// FILES-3: two runs of one checkout at one time run each task one time:
/// the second waits for the first, and finds its result.
#[test]
fn two_runs_at_one_time_run_each_task_one_time() {
    sim::check(|world| {
        let started = prepare(world);
        world.process({
            let started = Arc::clone(&started);
            move |invocation| {
                started
                    .lock()
                    .unwrap()
                    .push(invocation.script()?.to_owned());
                Some(Behaviour::exit(0).lasting(std::time::Duration::from_secs(3)))
            }
        });
        let setup = Setup::of(projects("pass"));
        let selected: Vec<TaskName> = vec!["a:test".parse().unwrap()];
        let both = world
            .run(async |sys| {
                let one = with_runner(
                    sys,
                    &setup.config,
                    &setup.projects,
                    &[],
                    &[],
                    async |runner| runner.run(&selected, &Options::default()).await.unwrap(),
                );
                let two = with_runner(
                    sys,
                    &setup.config,
                    &setup.projects,
                    &[],
                    &[],
                    async |runner| runner.run(&selected, &Options::default()).await.unwrap(),
                );
                futures::future::join(one, two).await
            })
            .finished()
            .unwrap();
        assert_eq!(
            started.lock().unwrap().len(),
            2,
            "d:test and a:test, one time each"
        );
        let states: Vec<String> = both.0.iter().chain(&both.1).map(row).collect();
        assert_eq!(
            states.iter().filter(|row| row.contains("cached")).count(),
            2,
            "{states:?}"
        );
    });
}

mod runs;
