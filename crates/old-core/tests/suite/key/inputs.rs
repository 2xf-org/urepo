//! The `inputs` field of a key: patterns, trees, git's ignore rules, and
//! what extensions add.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use urepo_old_core::key::{InputFiles, KeyError};
use urepo_old_core::model::{Hash, Pattern};
use urepo_sys::sim::World;

/// A workspace at `/work` with projects `hub/api` (which holds the nested
/// project `hub/api/plugin`), `core`, and `docs`.
fn workspace(files: &[(&str, &str)]) -> World {
    let mut world = World::new(0);
    for (path, text) in files {
        world
            .files_mut()
            .write(Path::new("/work").join(path), *text);
    }
    world
}

const PROJECTS: [&str; 4] = ["hub/api", "hub/api/plugin", "core", "docs"];

/// The inputs of a task of `hub/api` that depends on `core`.
struct Task {
    patterns: Vec<Pattern>,
    outputs: Vec<String>,
    files: Vec<String>,
    values: BTreeMap<String, String>,
}

impl Task {
    fn new(patterns: &[&str]) -> Self {
        Self {
            patterns: patterns
                .iter()
                .map(|text| text.parse().expect("the test writes a valid value"))
                .collect(),
            outputs: Vec::new(),
            files: Vec::new(),
            values: BTreeMap::new(),
        }
    }

    fn run<T>(
        &self,
        world: &mut World,
        ask: impl Fn(&InputFiles<'_>, &dyn urepo_sys::Sys) -> T,
    ) -> T {
        let projects: Vec<PathBuf> = PROJECTS.iter().map(PathBuf::from).collect();
        let dependencies = [PathBuf::from("core")];
        let inputs = InputFiles {
            workspace: Path::new("/work"),
            project: Path::new("hub/api"),
            dependencies: &dependencies,
            projects: &projects,
            patterns: &self.patterns,
            outputs: &self.outputs,
            files: &self.files,
            values: &self.values,
        };
        world
            .run(async |sys| ask(&inputs, sys))
            .finished()
            .expect("the run is not killed")
    }

    fn select(&self, world: &mut World) -> Vec<String> {
        let selected = self.run(world, |inputs, sys| {
            inputs.select(sys).expect("the fault-free world allows it")
        });
        selected.into_iter().collect()
    }

    fn hash(&self, world: &mut World) -> Hash {
        self.run(world, |inputs, sys| {
            inputs.hash(sys).expect("the fault-free world allows it")
        })
    }
}

const TREE: [(&str, &str); 8] = [
    ("hub/api/src/main.py", "print()"),
    ("hub/api/README.md", "api"),
    ("hub/api/plugin/plugin.py", "plugin"),
    ("hub/api/docs/guide.md", "guide"),
    ("core/lib.py", "core"),
    ("docs/index.md", "docs"),
    ("uv.lock", "lock"),
    ("README.md", "root"),
];

#[test]
fn the_default_patterns_take_the_project_and_its_dependencies() {
    let mut world = workspace(&TREE);
    assert_eq!(
        Task::new(&[".", "^"]).select(&mut world),
        [
            "core/lib.py",
            "hub/api/README.md",
            "hub/api/docs/guide.md",
            "hub/api/src/main.py",
        ]
    );
}

#[test]
fn a_nested_project_owns_its_files() {
    let mut world = workspace(&TREE);
    let selected = Task::new(&["."]).select(&mut world);
    assert!(
        !selected
            .iter()
            .any(|path| path.starts_with("hub/api/plugin/")),
        "{selected:?}"
    );
}

#[test]
fn an_exclamation_mark_removes_files() {
    let mut world = workspace(&TREE);
    assert_eq!(
        Task::new(&[".", "!docs/**", "!README.md"]).select(&mut world),
        ["hub/api/src/main.py"]
    );
    assert_eq!(
        Task::new(&[".", "!docs"]).select(&mut world),
        ["hub/api/README.md", "hub/api/src/main.py"]
    );
}

#[test]
fn an_exclusion_applies_to_what_came_before_it() {
    let mut world = workspace(&TREE);
    assert_eq!(
        Task::new(&["!docs/**", "."]).select(&mut world),
        Task::new(&["."]).select(&mut world)
    );
}

#[test]
fn an_ignored_file_is_not_an_input_until_a_pattern_names_it_exactly() {
    let mut files = TREE.to_vec();
    files.extend([
        (".gitignore", "*.log\nbuild/\n"),
        ("hub/api/debug.log", "noise"),
        ("hub/api/build/out.txt", "built"),
    ]);
    let mut world = workspace(&files);
    let tree = Task::new(&["."]).select(&mut world);
    assert!(!tree.contains(&"hub/api/debug.log".to_owned()), "{tree:?}");
    assert!(
        !tree.contains(&"hub/api/build/out.txt".to_owned()),
        "{tree:?}"
    );
    let globbed = Task::new(&["*.log", "build/**"]).select(&mut world);
    assert!(
        globbed.is_empty(),
        "a glob is not an exact name: {globbed:?}"
    );
    assert_eq!(
        Task::new(&["debug.log", "build/out.txt"]).select(&mut world),
        ["hub/api/build/out.txt", "hub/api/debug.log"]
    );
}

#[test]
fn a_nested_gitignore_can_take_back_a_file() {
    let mut files = TREE.to_vec();
    files.extend([
        (".gitignore", "*.log\n"),
        ("hub/api/.gitignore", "!keep.log\n"),
        ("hub/api/keep.log", "kept"),
        ("hub/api/drop.log", "dropped"),
    ]);
    let mut world = workspace(&files);
    let tree = Task::new(&["."]).select(&mut world);
    assert!(tree.contains(&"hub/api/keep.log".to_owned()), "{tree:?}");
    assert!(!tree.contains(&"hub/api/drop.log".to_owned()), "{tree:?}");
}

/// The tree with an editor's swap file and a local note, which `hub/api`'s
/// `.gitignore` takes back, and each of `extra`, a file of the home folder.
fn with_home_files(extra: &[(&str, &str)]) -> World {
    let mut files = TREE.to_vec();
    files.extend([
        ("hub/api/editor.swp", "swap"),
        ("hub/api/notes.local", "notes"),
        ("hub/api/.gitignore", "!notes.local\n"),
    ]);
    let mut world = workspace(&files);
    for (path, text) in extra {
        world.files_mut().write(*path, *text);
    }
    world
}

#[test]
fn the_global_excludes_file_at_gits_default_place_ignores_files() {
    let mut world = with_home_files(&[("/home/user/.config/git/ignore", "*.swp\n*.local\n")]);
    let tree = Task::new(&["."]).select(&mut world);
    assert!(!tree.contains(&"hub/api/editor.swp".to_owned()), "{tree:?}");
    assert!(
        tree.contains(&"hub/api/notes.local".to_owned()),
        "a .gitignore takes back what the global file ignores: {tree:?}"
    );
}

#[test]
fn core_excludes_file_names_the_global_excludes_file() {
    let mut world = with_home_files(&[
        ("/home/user/.config/git/ignore", "*.md\n"),
        (
            "/home/user/.gitconfig",
            "[core]\n\texcludesFile = ~/.gitignore_global\n",
        ),
        ("/home/user/.gitignore_global", "*.swp\n"),
    ]);
    let tree = Task::new(&["."]).select(&mut world);
    assert!(!tree.contains(&"hub/api/editor.swp".to_owned()), "{tree:?}");
    assert!(
        tree.contains(&"hub/api/README.md".to_owned()),
        "the default file is not read once a file is named: {tree:?}"
    );
}

#[test]
fn xdg_config_home_moves_the_default_global_excludes_file() {
    let mut world = with_home_files(&[
        ("/home/user/.config/git/ignore", "*.md\n"),
        ("/xdg/git/ignore", "*.swp\n"),
    ]);
    world.set_variable("XDG_CONFIG_HOME", "/xdg");
    let tree = Task::new(&["."]).select(&mut world);
    assert!(!tree.contains(&"hub/api/editor.swp".to_owned()), "{tree:?}");
    assert!(tree.contains(&"hub/api/README.md".to_owned()), "{tree:?}");
}

#[test]
fn the_git_folder_is_never_an_input() {
    let mut files = TREE.to_vec();
    files.push(("hub/api/.git/HEAD", "ref"));
    let mut world = workspace(&files);
    let tree = Task::new(&["."]).select(&mut world);
    assert!(!tree.iter().any(|path| path.contains(".git/")), "{tree:?}");
}

#[test]
fn patterns_that_select_the_same_files_give_the_same_hash() {
    let mut world = workspace(&TREE);
    let defaults = Task::new(&[".", "^"]).hash(&mut world);
    let globs = Task::new(&["**", "^"]).hash(&mut world);
    let pieces = Task::new(&["^", "src/main.py", "docs", "README.md"]).hash(&mut world);
    assert_eq!(defaults, globs);
    assert_eq!(defaults, pieces);
}

#[test]
fn the_order_files_were_written_in_does_not_change_the_hash() {
    let mut forward = workspace(&TREE);
    let mut reversed: Vec<_> = TREE.to_vec();
    reversed.reverse();
    let mut backward = workspace(&reversed);
    backward.advance(std::time::Duration::from_secs(3600));
    assert_eq!(
        Task::new(&[".", "^"]).hash(&mut forward),
        Task::new(&[".", "^"]).hash(&mut backward)
    );
}

#[test]
fn content_and_the_executable_bit_change_the_hash() {
    let task = Task::new(&[".", "^"]);
    let mut world = workspace(&TREE);
    let before = task.hash(&mut world);
    world
        .files_mut()
        .set_executable("/work/hub/api/src/main.py", true);
    let executable = task.hash(&mut world);
    world.files_mut().write("/work/core/lib.py", "core 2");
    let edited = task.hash(&mut world);
    assert_ne!(before, executable);
    assert_ne!(executable, edited);
}

#[test]
fn extension_files_and_values_join_the_inputs() {
    let mut world = workspace(&TREE);
    let mut task = Task::new(&["."]);
    let plain = task.hash(&mut world);
    task.files = vec!["uv.lock".to_owned(), "missing.lock".to_owned()];
    assert!(task.select(&mut world).contains(&"uv.lock".to_owned()));
    let locked = task.hash(&mut world);
    world.files_mut().write("/work/uv.lock", "lock 2");
    let relocked = task.hash(&mut world);
    task.values.insert("python".to_owned(), "3.13".to_owned());
    let valued = task.hash(&mut world);
    let distinct: BTreeSet<Hash> = [plain, locked, relocked, valued].into_iter().collect();
    assert_eq!(distinct.len(), 4);
}

#[test]
fn an_extension_folder_adds_the_files_of_its_tree() {
    let mut world = workspace(&[
        ("hub/api/src/main.py", "print()"),
        ("docs/index.md", "docs"),
        ("docs/.gitignore", "build/\n"),
        ("docs/build/page.html", "built"),
    ]);
    let mut task = Task::new(&["."]);
    task.files = vec!["docs".to_owned()];
    assert_eq!(
        task.select(&mut world),
        ["docs/.gitignore", "docs/index.md", "hub/api/src/main.py"]
    );
}

#[test]
fn a_pattern_that_is_not_a_glob_is_refused() {
    let mut world = workspace(&TREE);
    let error = Task::new(&["src/[a"]).run(&mut world, |inputs, sys| inputs.hash(sys).unwrap_err());
    assert!(matches!(error, KeyError::Pattern { .. }), "{error}");
}

/// A folder whose `.urepo/urepo.toml` holds `[workspace]` is another workspace:
/// none of its files is in a tree of this one.
#[test]
fn a_nested_workspace_is_in_no_tree() {
    let mut world = workspace(&[
        ("hub/api/src/main.py", "print()"),
        (
            "hub/api/examples/demo/.urepo/urepo.toml",
            "[workspace]\nname = \"demo\"\n",
        ),
        ("hub/api/examples/demo/main.py", "print()"),
        (
            "hub/api/examples/notes/urepo.toml",
            "[project]\nname = \"notes\"\n",
        ),
    ]);
    let selected = Task::new(&["."]).select(&mut world);
    assert_eq!(
        selected,
        ["hub/api/examples/notes/urepo.toml", "hub/api/src/main.py"]
    );
}

/// Where git does not ignore them, the files a task writes would otherwise
/// enter its own tree and change its next key.
#[test]
fn a_tasks_own_outputs_are_never_its_inputs() {
    let mut world = workspace(&[
        ("hub/api/src/main.py", "print()"),
        ("hub/api/out/app.bin", "built"),
        ("hub/api/out/sub/more.bin", "built"),
        ("core/out/lib.bin", "built"),
    ]);
    let mut task = Task::new(&[".", "^", "out/app.bin"]);
    task.outputs = vec!["out/**".to_owned()];
    assert_eq!(
        task.select(&mut world),
        ["core/out/lib.bin", "hub/api/src/main.py"],
        "another project's outputs still count"
    );
}

/// `.urepo` at the workspace root holds urepo's own files, and is in no
/// tree, so the root file and the lock file reach a key only through the key
/// document's fields. A `.urepo` folder deeper down is an ordinary folder.
#[test]
fn the_urepo_folder_of_the_root_is_in_no_tree() {
    let mut world = workspace(&[
        ("urepo", "#!/bin/sh\n"),
        (".urepo/urepo.toml", "[workspace]\nname = \"w\"\n"),
        (".urepo/urepo.lock", "v = 1\n"),
        (".urepo/extensions/cmake.toml", "name = \"cmake\"\n"),
        ("core/.urepo/notes.txt", "notes"),
    ]);
    let patterns: Vec<Pattern> = vec![Pattern::Project];
    let inputs = InputFiles {
        workspace: Path::new("/work"),
        project: Path::new(""),
        dependencies: &[],
        projects: &[],
        patterns: &patterns,
        outputs: &[],
        files: &[],
        values: &BTreeMap::new(),
    };
    let selected = world
        .run(async |sys| inputs.select(sys).expect("the fault-free world allows it"))
        .finished()
        .expect("the run is not killed");
    assert_eq!(
        selected.into_iter().collect::<Vec<_>>(),
        ["core/.urepo/notes.txt", "urepo"]
    );
}

#[test]
fn a_slash_takes_files_from_the_workspace_root() {
    let mut world = workspace(&[
        ("hub/api/src/main.py", "print()"),
        ("compose.yaml", "services: {}"),
        ("tools/testing/run.mjs", "run"),
        ("tools/testing/fixtures/a.json", "{}"),
        ("tools/release/deploy.sh", "deploy"),
        ("README.md", "root"),
    ]);
    assert_eq!(
        Task::new(&[
            ".",
            "/compose.yaml",
            "/tools/testing/**",
            "!/tools/testing/fixtures/**"
        ])
        .select(&mut world),
        [
            "compose.yaml",
            "hub/api/src/main.py",
            "tools/testing/run.mjs",
        ]
    );
    assert_eq!(
        Task::new(&["/tools/testing"]).select(&mut world),
        ["tools/testing/fixtures/a.json", "tools/testing/run.mjs"],
        "a folder without wildcards adds its tree"
    );
    assert_eq!(Task::new(&["/*.md"]).select(&mut world), ["README.md"]);
    assert_eq!(
        Task::new(&[".", "!/hub/api/src/**"]).select(&mut world),
        Vec::<String>::new()
    );
}

#[test]
fn a_change_to_a_root_file_a_slash_names_changes_the_hash() {
    let mut world = workspace(&[("hub/api/main.py", "print()"), ("compose.yaml", "a")]);
    let task = Task::new(&[".", "/compose.yaml"]);
    let before = task.hash(&mut world);
    world
        .files_mut()
        .write("/work/compose.yaml", "services: {}");
    assert_ne!(task.hash(&mut world), before);
    let without = Task::new(&["."]);
    let unrelated = without.hash(&mut world);
    world.files_mut().write("/work/compose.yaml", "b");
    assert_eq!(without.hash(&mut world), unrelated);
}

/// Checks that a pattern from the workspace root takes the files of every
/// project it covers, nested ones included, since it names workspace paths
/// rather than the task's own tree.
#[test]
fn a_slash_pattern_crosses_into_nested_projects() {
    let mut world = workspace(&[
        ("hub/api/main.py", "print()"),
        ("hub/api/plugin/hook.py", "hook()"),
        ("docs/conf.py", "conf"),
        ("tools/lint.py", "lint"),
        ("tools/README.md", "read me"),
    ]);
    assert_eq!(
        Task::new(&["/**/*.py"]).select(&mut world),
        [
            "docs/conf.py",
            "hub/api/main.py",
            "hub/api/plugin/hook.py",
            "tools/lint.py",
        ]
    );
    assert_eq!(
        Task::new(&["."]).select(&mut world),
        ["hub/api/main.py"],
        "the project's own tree still stops at a nested project"
    );
}
