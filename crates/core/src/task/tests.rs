//! The run of tasks, over many seeds of a simulated world.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use urepo_api::{Config, Link, Project, Task, TaskName};
use urepo_sys::sim::{self, Behaviour, World};

use crate::task::{Finished, Runner, State};

fn task(name: &str, run: &str, outputs: &[&str]) -> Task {
    Task {
        name: name.to_owned(),
        run: vec![run.to_owned()],
        after: vec![format!("^{name}")],
        outputs: outputs.iter().map(|output| (*output).to_owned()).collect(),
        env: Vec::new(),
        secrets: Vec::new(),
        from: "python".to_owned(),
        unsupported: Vec::new(),
    }
}

fn project(name: &str, needs: &[&str], tasks: Vec<Task>) -> Project {
    Project {
        name: name.to_owned(),
        path: name.to_owned(),
        lang: "python".to_owned(),
        needs: needs
            .iter()
            .map(|needed| Link {
                project: (*needed).to_owned(),
                from: format!("{name}/pyproject.toml"),
            })
            .collect(),
        deploy: None,
        tasks,
        unsupported: Vec::new(),
    }
}

/// `a` needs `d`, and `c` has a build that writes `dist`.
fn projects(d_test: &str) -> Vec<Project> {
    vec![
        project("a", &["d"], vec![task("test", "pass", &[])]),
        project("c", &[], vec![task("build", "build", &["dist"])]),
        project("d", &[], vec![task("test", d_test, &[])]),
    ]
}

fn files() -> Vec<String> {
    ["a/app.py", "c/index.html", "d/prices.py"]
        .map(str::to_owned)
        .to_vec()
}

/// A world with the files of the projects, where `build` writes
/// `dist/index.html`, `fail` fails, and every other command passes. It
/// counts the commands that start.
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
        Some(match script.as_str() {
            "build" => Behaviour::exit(0).writes("dist/index.html", "<h1>"),
            "fail" => Behaviour::exit(1).stdout("assert 3 == 4\n"),
            _ => Behaviour::exit(0),
        })
    });
    started
}

/// Runs `selected`, and returns each row as `task state reason`.
fn run(world: &mut World, projects: &[Project], selected: &[&str]) -> Vec<String> {
    let config = Config {
        check: vec!["test".to_owned()],
        ..Config::default()
    };
    let files = files();
    let selected: Vec<TaskName> = selected.iter().map(|name| name.parse().unwrap()).collect();
    let finished: Vec<Finished> = world
        .run(async |sys| {
            let runner = Runner::new(
                sys,
                Path::new("/repo"),
                PathBuf::from("/cache"),
                &config,
                projects,
                &files,
            );
            runner.run(&selected).await.unwrap()
        })
        .finished()
        .unwrap();
    finished.iter().map(row).collect()
}

fn row(finished: &Finished) -> String {
    let state = match &finished.state {
        State::Ran => "ran".to_owned(),
        State::Cached => "cached".to_owned(),
        State::Failed { output } => format!("failed ({output})"),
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
        assert_eq!(
            started.lock().unwrap().len(),
            5,
            "each task runs at most once in a run"
        );
    });
}

#[test]
fn a_task_that_fails_skips_what_waits_for_it_and_runs_again() {
    sim::check(|world| {
        prepare(world);
        let projects = projects("fail");
        let failed = [
            "d:test failed (assert 3 == 4) first run",
            "a:test skipped for d:test",
        ];
        assert_eq!(run(world, &projects, &["a:test"]), failed);
        assert_eq!(run(world, &projects, &["a:test"]), failed);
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
fn a_plan_runs_nothing_and_says_why() {
    sim::check(|world| {
        let started = prepare(world);
        let projects = projects("pass");
        run(world, &projects, &["d:test"]);
        world
            .files_mut()
            .write("/repo/d/prices.py", "def total(prices): return 0");
        let config = Config::default();
        let files = files();
        let planned = world
            .run(async |sys| {
                let runner = Runner::new(
                    sys,
                    Path::new("/repo"),
                    PathBuf::from("/cache"),
                    &config,
                    &projects,
                    &files,
                );
                runner
                    .plan(&["a:test".parse().unwrap(), "c:build".parse().unwrap()])
                    .unwrap()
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
                "c:build first run",
                "d:test prices.py changed",
                "a:test first run"
            ]
        );
        assert_eq!(started.lock().unwrap().len(), 1);
    });
}
