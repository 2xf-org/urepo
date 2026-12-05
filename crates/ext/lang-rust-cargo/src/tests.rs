//! The tests of `find` and `tasks` on the simulator.

use std::path::PathBuf;

use urepo_api::{FindAnswer, FindQuestion, FoundProject, Language, TasksQuestion};
use urepo_sys::sim::World;

use crate::Cargo;

const ROOT: &str = "/work/acme";

/// The text of a file of the large fixture, from its `tree`.
macro_rules! large {
    ($path:literal) => {
        include_str!(concat!("../../../cli/tests/fixtures/large/tree/", $path))
    };
}

/// The crates of the Cargo workspace `engine` of the large fixture.
const ENGINE: [(&str, &str); 20] = [
    ("auth", large!("engine/crates/auth/Cargo.toml")),
    ("bench", large!("engine/crates/bench/Cargo.toml")),
    ("cache", large!("engine/crates/cache/Cargo.toml")),
    ("cli", large!("engine/crates/cli/Cargo.toml")),
    ("client", large!("engine/crates/client/Cargo.toml")),
    ("codec", large!("engine/crates/codec/Cargo.toml")),
    ("config", large!("engine/crates/config/Cargo.toml")),
    ("exec", large!("engine/crates/exec/Cargo.toml")),
    ("index", large!("engine/crates/index/Cargo.toml")),
    ("log", large!("engine/crates/log/Cargo.toml")),
    ("metrics", large!("engine/crates/metrics/Cargo.toml")),
    ("net", large!("engine/crates/net/Cargo.toml")),
    ("plan", large!("engine/crates/plan/Cargo.toml")),
    ("query", large!("engine/crates/query/Cargo.toml")),
    ("rpc", large!("engine/crates/rpc/Cargo.toml")),
    ("server", large!("engine/crates/server/Cargo.toml")),
    ("storage", large!("engine/crates/storage/Cargo.toml")),
    ("testkit", large!("engine/crates/testkit/Cargo.toml")),
    ("types", large!("engine/crates/types/Cargo.toml")),
    ("util", large!("engine/crates/util/Cargo.toml")),
];

/// Writes `files`, each a path from the root and its text.
fn write(world: &mut World, files: &[(&str, &str)]) {
    for (path, text) in files {
        world.files_mut().write(format!("{ROOT}/{path}"), *text);
    }
}

/// The folder of each file of `files`, and each folder above it.
fn folders(files: &[(&str, &str)]) -> Vec<String> {
    let mut folders = vec![".".to_owned()];
    for (path, _) in files {
        let mut path = *path;
        while let Some((parent, _)) = path.rsplit_once('/') {
            if !folders.iter().any(|known| known == parent) {
                folders.push(parent.to_owned());
            }
            path = parent;
        }
    }
    folders
}

fn find(world: &mut World, folders: Vec<String>) -> Result<FindAnswer, urepo_api::ExtensionError> {
    let question = FindQuestion {
        root: PathBuf::from(ROOT),
        folders,
    };
    world
        .run(async |sys| Cargo.find(sys, &question).await)
        .finished()
        .unwrap()
}

/// The answer to `find` for a repository of `files`.
fn answer(files: &[(&str, &str)]) -> FindAnswer {
    let mut world = World::new(1);
    write(&mut world, files);
    find(&mut world, folders(files)).unwrap()
}

/// Each project as its folder, its workspace, and the folders it needs.
fn shape(answer: &FindAnswer) -> Vec<(String, String, Vec<String>)> {
    answer
        .projects
        .iter()
        .map(|project| {
            let needs = project.needs.iter().map(|link| link.path.clone()).collect();
            (project.path.clone(), project.workspace.clone(), needs)
        })
        .collect()
}

fn project<'answer>(answer: &'answer FindAnswer, path: &str) -> &'answer FoundProject {
    answer
        .projects
        .iter()
        .find(|project| project.path == path)
        .unwrap_or_else(|| panic!("{path} is a project"))
}

fn engine_files() -> Vec<(String, &'static str)> {
    let mut files: Vec<(String, &'static str)> = ENGINE
        .iter()
        .map(|(name, text)| (format!("engine/crates/{name}/Cargo.toml"), *text))
        .collect();
    files.push(("engine/Cargo.toml".to_owned(), large!("engine/Cargo.toml")));
    files.push(("engine/Cargo.lock".to_owned(), large!("engine/Cargo.lock")));
    files.push((
        "engine/rust-toolchain.toml".to_owned(),
        large!("engine/rust-toolchain.toml"),
    ));
    files.push((
        "engine/crates/server/src/lib.rs".to_owned(),
        large!("engine/crates/server/src/lib.rs"),
    ));
    files
}

fn engine(files: &[(String, &str)]) -> FindAnswer {
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), *text))
        .collect();
    answer(&borrowed)
}

#[test]
fn each_crate_of_the_large_engine_is_a_project_of_one_workspace() {
    let answer = engine(&engine_files());
    assert_eq!(answer.projects.len(), 20);
    assert_eq!(answer.workspaces.len(), 1);
    let workspace = &answer.workspaces[0];
    assert_eq!(workspace.path, "engine");
    assert_eq!(
        workspace.files,
        ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"]
    );
    assert_eq!(workspace.lockfile.as_deref(), Some("Cargo.lock"));
    assert_eq!(workspace.stub, ["Cargo.toml"]);
    assert_eq!(
        workspace.keep,
        [
            "~/.cargo/registry/index",
            "~/.cargo/registry/cache",
            "~/.cargo/git/db",
            "target"
        ]
    );
    assert_eq!(workspace.install, None);
    assert!(workspace.made.is_empty());
    let needs = |path: &str| -> Vec<String> {
        project(&answer, path)
            .needs
            .iter()
            .map(|link| link.path.clone())
            .collect()
    };
    assert_eq!(
        needs("engine/crates/server"),
        [
            "engine/crates/config",
            "engine/crates/exec",
            "engine/crates/metrics",
            "engine/crates/rpc"
        ]
    );
    assert_eq!(
        needs("engine/crates/bench"),
        ["engine/crates/exec", "engine/crates/testkit"],
        "a dev-dependency is a link"
    );
    assert!(needs("engine/crates/types").is_empty());
    assert_eq!(
        project(&answer, "engine/crates/server").needs[0].from,
        "engine/crates/server/Cargo.toml"
    );
    for found in &answer.projects {
        assert_eq!(found.workspace, "engine");
        assert!(found.locked.is_some(), "{} has locked crates", found.path);
    }
    assert!(answer.read.contains(&"engine/Cargo.lock".to_owned()));
    assert!(answer.read.contains(&"engine/Cargo.toml".to_owned()));
    assert_eq!(answer.read.len(), 22);
}

#[test]
fn a_bump_in_the_engine_lock_changes_only_the_crates_that_use_it() {
    let files = engine_files();
    let before = engine(&files);
    let lock = large!("engine/Cargo.lock");
    let entry = "name = \"argot\"\nversion = \"4.1.0\"";
    assert!(lock.contains(entry), "the lock of the fixture has argot");
    let bumped = lock.replace(entry, "name = \"argot\"\nversion = \"4.1.1\"");
    let mut changed = files.clone();
    for (path, text) in &mut changed {
        if path == "engine/Cargo.lock" {
            *text = bumped.as_str();
        }
    }
    let after = engine(&changed);
    let mut moved: Vec<&str> = before
        .projects
        .iter()
        .zip(&after.projects)
        .filter(|(old, new)| old.locked != new.locked)
        .map(|(old, _)| old.path.as_str())
        .collect();
    moved.sort_unstable();
    assert!(moved.contains(&"engine/crates/cli"), "cli uses argot");
    assert!(
        !moved.contains(&"engine/crates/types"),
        "types uses nothing of the registry that reaches argot"
    );
    assert!(moved.len() < 20);
}

/// The shape of 2xf: independent workspaces with their own locks, a member
/// outside the folder of its workspace, a nested workspace, and a folder
/// that git ignores.
const SPLIT: [(&str, &str); 11] = [
    (
        "apps/cloud/Cargo.toml",
        "[workspace]\nmembers = [\"api\", \"../../packages/cloud/bindings\"]\n",
    ),
    (
        "apps/cloud/Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"api\"\nversion = \"0.1.0\"\ndependencies = [\"bindings\"]\n\n[[package]]\nname = \"bindings\"\nversion = \"0.1.0\"\n",
    ),
    (
        "apps/cloud/rust-toolchain.toml",
        "[toolchain]\nchannel = \"1.94.0\"\n",
    ),
    (
        "apps/cloud/api/Cargo.toml",
        "[package]\nname = \"api\"\nversion = \"0.1.0\"\n\n[dependencies]\nbindings = { path = \"../../../packages/cloud/bindings\" }\n",
    ),
    (
        "packages/cloud/bindings/Cargo.toml",
        "[package]\nname = \"bindings\"\nversion = \"0.1.0\"\nworkspace = \"../../../apps/cloud\"\n",
    ),
    (
        "packages/subway/Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"crates/old\"]\n\n[workspace.dependencies]\nsubway-core = { path = \"crates/core\" }\n",
    ),
    ("packages/subway/Cargo.lock", "version = 3\n"),
    (
        "packages/subway/crates/core/Cargo.toml",
        "[package]\nname = \"subway-core\"\nversion = \"0.1.0\"\n",
    ),
    (
        "packages/subway/crates/cli/Cargo.toml",
        "[package]\nname = \"subway-cli\"\nversion = \"0.1.0\"\n\n[target.'cfg(unix)'.dependencies]\nsubway-core = { workspace = true }\n",
    ),
    (
        "packages/subway/crates/old/Cargo.toml",
        "[package]\nname = \"subway-old\"\nversion = \"0.1.0\"\n",
    ),
    (
        "apps/site/.docs/Cargo.toml",
        "[package]\nname = \"docs\"\nversion = \"0.1.0\"\n",
    ),
];

#[test]
fn the_layout_of_2xf_has_one_workspace_for_each_root() {
    let mut world = World::new(1);
    write(&mut world, &SPLIT);
    let folders: Vec<String> = folders(&SPLIT)
        .into_iter()
        .filter(|folder| !folder.ends_with(".docs"))
        .collect();
    let answer = find(&mut world, folders).unwrap();
    let to_strings =
        |items: &[&str]| -> Vec<String> { items.iter().map(|item| (*item).to_owned()).collect() };
    assert_eq!(
        shape(&answer),
        [
            (
                "apps/cloud/api".to_owned(),
                "apps/cloud".to_owned(),
                to_strings(&["packages/cloud/bindings"])
            ),
            (
                "packages/cloud/bindings".to_owned(),
                "apps/cloud".to_owned(),
                Vec::new()
            ),
            (
                "packages/subway/crates/cli".to_owned(),
                "packages/subway".to_owned(),
                to_strings(&["packages/subway/crates/core"])
            ),
            (
                "packages/subway/crates/core".to_owned(),
                "packages/subway".to_owned(),
                Vec::new()
            ),
            (
                "packages/subway/crates/old".to_owned(),
                "packages/subway/crates/old".to_owned(),
                Vec::new()
            ),
        ]
    );
    let paths: Vec<&str> = answer
        .workspaces
        .iter()
        .map(|workspace| workspace.path.as_str())
        .collect();
    assert_eq!(
        paths,
        [
            "apps/cloud",
            "packages/subway",
            "packages/subway/crates/old"
        ]
    );
    assert_eq!(
        answer.workspaces[0].files,
        ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"]
    );
    assert!(
        answer.workspaces[2].stub.is_empty(),
        "a lone crate has no other member"
    );
    assert_eq!(answer.workspaces[2].lockfile, None);
    assert!(project(&answer, "apps/cloud/api").locked.is_some());
    assert_eq!(
        project(&answer, "packages/subway/crates/core").locked,
        None,
        "a lock without the entry of the crate cannot tell"
    );
}

#[test]
fn a_path_dependency_below_the_root_is_a_member_and_one_outside_is_its_own() {
    let files = [
        (
            "Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[workspace]\n\n[dependencies]\nhelper = { path = \"helper\" }\nshared = { path = \"../shared\" }\n",
        ),
        (
            "helper/Cargo.toml",
            "[package]\nname = \"helper\"\nversion = \"0.1.0\"\n",
        ),
    ];
    let answer = answer(&files);
    assert_eq!(
        shape(&answer),
        [
            (".".to_owned(), ".".to_owned(), vec!["helper".to_owned()]),
            ("helper".to_owned(), ".".to_owned(), Vec::new()),
        ],
        "../shared leaves the repository, so it is no link"
    );
}

#[test]
fn a_repository_without_cargo_has_no_rust_project() {
    let answer = answer(&[("a/pyproject.toml", "[project]\nname = \"a\"\n")]);
    assert_eq!(answer, FindAnswer::default());
}

/// A manifest that is not TOML fails its own crate, with the fix. A crate
/// that names it by `path` links to it, and the other crates are found as
/// always.
#[test]
fn a_manifest_that_is_not_toml_fails_only_its_crate() {
    let answer = answer(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
        ("crates/broken/Cargo.toml", "[package\n"),
        (
            "crates/app/Cargo.toml",
            "[package]\nname = \"app\"\n\n[dependencies]\nbroken = { path = \"../broken\" }\n",
        ),
        ("crates/other/Cargo.toml", "[package]\nname = \"other\"\n"),
    ]);
    assert_eq!(
        shape(&answer),
        [
            (
                "crates/app".to_owned(),
                ".".to_owned(),
                vec!["crates/broken".to_owned()]
            ),
            ("crates/broken".to_owned(), ".".to_owned(), vec![]),
            ("crates/other".to_owned(), ".".to_owned(), vec![]),
        ]
    );
    let failure = project(&answer, "crates/broken").failure.as_ref().unwrap();
    assert!(
        failure
            .error
            .starts_with("crates/broken/Cargo.toml cannot be read"),
        "{failure}"
    );
    assert_eq!(failure.fix, "correct crates/broken/Cargo.toml");
    assert!(project(&answer, "crates/app").failure.is_none());
    assert!(answer.read.contains(&"crates/broken/Cargo.toml".to_owned()));
}

#[test]
fn a_member_glob_that_is_not_a_glob_names_the_fix() {
    let mut world = World::new(1);
    write(
        &mut world,
        &[("Cargo.toml", "[workspace]\nmembers = [\"[\"]\n")],
    );
    let error = find(&mut world, vec![".".to_owned()]).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("fix: correct [workspace] in Cargo.toml"),
        "{error}"
    );
}

fn tasks(files: &[(&str, &str)], path: &str) -> Vec<urepo_api::FoundTask> {
    let mut world = World::new(1);
    write(&mut world, files);
    let question = TasksQuestion {
        root: PathBuf::from(ROOT),
        project: FoundProject {
            path: path.to_owned(),
            workspace: ".".to_owned(),
            needs: Vec::new(),
            locked: None,
            failure: None,
        },
    };
    world
        .run(async |sys| Cargo.tasks(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap()
        .tasks
}

#[test]
fn each_crate_has_four_tasks_that_run_with_one_command_for_the_workspace() {
    let found = tasks(
        &[
            ("crates/app/Cargo.toml", "[package]\nname = \"app-core\"\n"),
            ("crates/app/src/lib.rs", ""),
        ],
        "crates/app",
    );
    let rows: Vec<(&str, &str, Vec<&str>)> = found
        .iter()
        .map(|task| {
            let after = task.after.iter().map(String::as_str).collect();
            (task.name.as_str(), task.run[0].as_str(), after)
        })
        .collect();
    assert_eq!(
        rows[0],
        (
            "build",
            "cargo build --locked -p app-core --all-targets",
            vec!["^build"]
        )
    );
    assert_eq!(rows[1].0, "test");
    assert_eq!(rows[1].2, ["^test"]);
    assert_eq!(
        rows[2],
        (
            "lint",
            "cargo clippy --locked -p app-core --all-targets -- -D warnings",
            vec![]
        )
    );
    assert_eq!(rows[3], ("format", "cargo fmt -p app-core --check", vec![]));
    for task in &found {
        assert_eq!(task.from, "rust");
        assert_eq!(task.run.len(), 1);
        assert!(task.outputs.is_empty());
        let together = task
            .together
            .as_ref()
            .expect("a crate task runs with the others");
        assert_eq!(together.each, "-p app-core");
        assert!(together.run[0].contains("{each}"), "{together:?}");
    }
    assert_eq!(found[1].tools, ["cargo-nextest"]);
}

#[test]
fn the_test_task_runs_one_shard_with_nextest() {
    let library = tasks(
        &[
            ("app/Cargo.toml", "[package]\nname = \"app\"\n"),
            ("app/src/lib.rs", ""),
        ],
        "app",
    );
    assert_eq!(
        library[1].run[0],
        "if [ -z \"$UREPO_SHARD\" ]; then cargo test --locked -p app; else cargo nextest run --locked -p app --no-tests=pass --partition \"slice:$UREPO_SHARD\" && if [ \"${UREPO_SHARD%/*}\" = 1 ]; then cargo test --locked -p app --doc; fi; fi"
    );
    let binary = tasks(&[("app/Cargo.toml", "[package]\nname = \"app\"\n")], "app");
    assert_eq!(
        binary[1].run[0],
        "if [ -z \"$UREPO_SHARD\" ]; then cargo test --locked -p app; else cargo nextest run --locked -p app --no-tests=pass --partition \"slice:$UREPO_SHARD\"; fi",
        "a crate with no library has no doctests"
    );
    let declared = tasks(
        &[(
            "app/Cargo.toml",
            "[package]\nname = \"app\"\n\n[lib]\npath = \"lib.rs\"\n",
        )],
        "app",
    );
    assert!(
        declared[1].run[0].contains("--doc"),
        "[lib] makes a library"
    );
}

#[test]
fn a_virtual_manifest_has_no_task() {
    assert!(tasks(&[("Cargo.toml", "[workspace]\nmembers = []\n")], ".").is_empty());
}
