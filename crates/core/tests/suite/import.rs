//! `urepo config import mise` translates the `mise.toml` of real repositories,
//! or lists each task it cannot translate with the reason.

use std::collections::BTreeSet;
use std::path::Path;

use crate::support::session;
use toml_edit::DocumentMut;
use urepo_core::config::Configuration;
use urepo_core::import;
use urepo_core::import::{ConfigImportRequest, ConfigImportView, Outcome};
use urepo_core::model::{DryRun, ToolName};
use urepo_sys::sim::{Faults, Kill, World};

const WORKSPACE: &str = "/w";

/// A root file with a comment that the import must keep.
const ROOT: &str =
    "# the root file of the repository\n[workspace]\nname = \"w\"\nurepo = \"0.1.0\"\n";

/// Each fixture with how many of its tasks are translated and how many are
/// left out.
const FIXTURES: [(&str, &str, usize, usize); 3] = [
    (
        "bimetal",
        include_str!("../fixtures/mise/bimetal.toml"),
        5,
        1,
    ),
    (
        "monorepo",
        include_str!("../fixtures/mise/monorepo.toml"),
        16,
        17,
    ),
    (
        "scripts",
        include_str!("../fixtures/mise/scripts.toml"),
        15,
        2,
    ),
];

/// The tools of the catalog, as far as these tests need.
fn known_tools() -> Vec<ToolName> {
    ["node", "python", "uv", "go", "deno"]
        .iter()
        .map(|name| name.parse().expect("a valid tool name"))
        .collect()
}

/// The names of the tasks of a `mise.toml`, in order.
fn task_names(mise: &str) -> Vec<String> {
    let document: DocumentMut = mise.parse().expect("the fixture is TOML");
    document
        .get("tasks")
        .and_then(|tasks| tasks.as_table_like())
        .map(|tasks| tasks.iter().map(|(name, _)| name.to_owned()).collect())
        .unwrap_or_default()
}

/// The first parts of task names that group tasks without naming a project:
/// `shortcut:test` and `portal:ui:build` belong to the project that their
/// `dir` names.
const NOT_PROJECTS: [&str; 4] = ["shortcut", "portal", "policy", "site"];

/// Every folder that a task's name or `dir` names, so that each is a project.
fn projects(mise: &str) -> Vec<String> {
    let document: DocumentMut = mise.parse().expect("the fixture is TOML");
    let mut projects = BTreeSet::new();
    let tasks = document
        .get("tasks")
        .and_then(|tasks| tasks.as_table_like());
    for (name, item) in tasks.into_iter().flat_map(|tasks| tasks.iter()) {
        if let Some((prefix, _)) = name.rsplit_once(':')
            && !prefix.ends_with(":nowhere")
            && !NOT_PROJECTS
                .iter()
                .any(|name| prefix.split(':').next() == Some(name))
        {
            projects.insert(prefix.replace(':', "/"));
        }
        let dir = item
            .as_table_like()
            .and_then(|table| table.get("dir"))
            .and_then(|dir| dir.as_str());
        if let Some(dir) = dir {
            projects.insert(dir.to_owned());
        }
    }
    projects.into_iter().collect()
}

/// A world with the root file and `mise`, and the projects it names.
fn world(mise: &str) -> World {
    let mut world = World::new(1);
    world.files_mut().write("/w/.urepo/urepo.toml", ROOT);
    world.files_mut().write("/w/mise.toml", mise);
    world.files_mut().write("/w/tools/gen.py", "print()");
    world
}

fn import(world: &mut World, mise: &str, dry_run: DryRun) -> ConfigImportView {
    let projects = projects(mise);
    let tools = known_tools();
    let request = ConfigImportRequest {
        projects: &projects,
        folders: &[],
        known_tools: &tools,
        dry_run,
    };
    world
        .run(async |sys| import::mise(&session::at(sys, Path::new(WORKSPACE)), &request))
        .finished()
        .expect("the run finishes")
        .expect("the import succeeds")
}

fn text(world: &mut World, path: &str) -> String {
    let bytes = world.files().read(path).expect("the file exists");
    String::from_utf8(bytes.to_vec()).expect("the file is text")
}

/// The whole workspace's files, to compare before and after.
fn snapshot(world: &mut World) -> Vec<(String, Vec<u8>)> {
    let paths: Vec<_> = world.files().paths().map(Path::to_path_buf).collect();
    paths
        .into_iter()
        .filter_map(|path| {
            let bytes = world.files().read(&path)?.to_vec();
            Some((path.display().to_string(), bytes))
        })
        .collect()
}

/// Loads the workspace and each project file the import wrote.
fn assert_loads(world: &mut World, mise: &str) {
    let projects = projects(mise);
    world
        .run(async |sys| {
            let configuration =
                Configuration::load(sys, Path::new(WORKSPACE), &[]).expect("the root file loads");
            for project in &projects {
                configuration
                    .load_project(sys, Path::new(project))
                    .expect("the project file loads");
            }
        })
        .finished()
        .expect("the run finishes");
}

/// The comment lines of a TOML file, leaving out the lines of its
/// multi-line strings.
fn comments(text: &str) -> Vec<String> {
    let mut inside = false;
    let mut comments = Vec::new();
    for line in text.lines() {
        if !inside && line.trim_start().starts_with('#') {
            comments.push(line.to_owned());
        }
        let marks = line.matches("'''").count() + line.matches("\"\"\"").count();
        if marks % 2 == 1 {
            inside = !inside;
        }
    }
    comments
}

fn counts(view: &ConfigImportView) -> (usize, usize, usize) {
    let mut counts = (0, 0, 0);
    for task in &view.tasks {
        match task.outcome {
            Outcome::Translated { .. } => counts.0 += 1,
            Outcome::AlreadyPresent { .. } => counts.1 += 1,
            Outcome::ToPort { .. } => counts.2 += 1,
        }
    }
    counts
}

/// A mise file with one task of each shape that a rule decides.
const SMALL: &str = r##"
# Tasks of the sample.
[tools]
node = "22.1.0"
rust = "1.94.0"
elixir = "1.17.0"
go = "latest"

[vars]
flags = "--locked"

[env]
MODE = "{{vars.flags}}"
LOCATION = "tools/bin"

[tasks]
# Checks the core.
"packages:core:test" = { description = "Tests", run = "cargo test {{vars.flags}}", sources = ["packages/core/src/**"], outputs = ["packages/core/target/report"] }
"packages:core:lint" = { run = ["mise run packages:core:test", "cargo clippy"] }
"packages:core:wide" = { run = "cargo test", depends = ["packages:core:test", "packages:core:slow"] }
"packages:core:slow" = { run = "cargo test --release", run_windows = "cargo test" }
"packages:core:needs-slow" = { run = "cargo bench", depends = ["packages:core:slow"] }
"packages:core:with-env" = { run = "cargo test", env = { A = "1" } }
"packages:core:script" = { run = "#!/usr/bin/env bash\necho hi" }
"packages:core:with-tools" = { run = "node x.js", tools = { node = "20.1.0" } }
"packages:core:after" = { run = "cargo test", depends_post = ["packages:core:lint"] }
"packages:core:waiting" = { run = "cargo test", wait_for = ["packages:core:lint"] }
"packages:core:everything" = { depends = ["packages:core:test", "packages:core:lint"] }
"packages:core:mixed" = { run = ["cargo build", "mise run packages:core:test"] }
"policy:docs" = { run = "cargo doc" }
"policy-docs" = { run = "cargo doc --all" }
rooted = { run = "#!/usr/bin/env bash\necho root" }
plain = { run = "#!/bin/sh\necho plain" }
"packages:core:arg" = { run = "echo {{arg(name='x')}}" }
"packages:core:aliased" = { run = "cargo doc", alias = "doc", hide = true, confirm = "Build the docs?" }
"packages:core:multi" = { run = "cargo fmt\ncargo test" }
"packages:nowhere:test" = { run = "cargo test" }
loose = { run = "cargo run" }
"##;

fn small_request<'call>(
    projects: &'call [String],
    tools: &'call [ToolName],
    dry_run: DryRun,
) -> ConfigImportRequest<'call> {
    ConfigImportRequest {
        projects,
        folders: &[],
        known_tools: tools,
        dry_run,
    }
}

fn import_small(world: &mut World) -> ConfigImportView {
    let projects = vec!["packages/core".to_owned()];
    let tools = known_tools();
    let request = small_request(&projects, &tools, DryRun::Off);
    world
        .run(async |sys| import::mise(&session::at(sys, Path::new(WORKSPACE)), &request))
        .finished()
        .expect("the run finishes")
        .expect("the import succeeds")
}

fn outcome_of<'view>(view: &'view ConfigImportView, task: &str) -> &'view Outcome {
    &view
        .tasks
        .iter()
        .find(|candidate| candidate.task == task)
        .unwrap_or_else(|| panic!("{task} is in the view"))
        .outcome
}

fn reason_of(view: &ConfigImportView, task: &str) -> String {
    match outcome_of(view, task) {
        Outcome::ToPort { reason } => reason.clone(),
        other => panic!("{task} was not to port: {other:?}"),
    }
}

#[test]
fn every_task_of_each_fixture_is_translated_or_listed_with_its_reason() {
    for (name, mise, translated, to_port) in FIXTURES {
        let mut world = world(mise);
        let view = import(&mut world, mise, DryRun::Off);
        let names: Vec<&str> = view.tasks.iter().map(|task| task.task.as_str()).collect();
        assert_eq!(
            names,
            task_names(mise),
            "{name}: the view lists each task once, in order"
        );
        assert_eq!(counts(&view), (translated, 0, to_port), "{name}");
        for task in &view.tasks {
            if let Outcome::ToPort { reason } = &task.outcome {
                assert!(!reason.is_empty(), "{name}: {} has no reason", task.task);
            }
        }
    }
}

#[test]
fn the_files_written_for_each_fixture_load() {
    for (name, mise, ..) in FIXTURES {
        let mut world = world(mise);
        import(&mut world, mise, DryRun::Off);
        assert_loads(&mut world, mise);
        let _ = name;
    }
}

#[test]
fn a_second_run_changes_nothing() {
    for (name, mise, ..) in FIXTURES {
        let mut world = world(mise);
        import(&mut world, mise, DryRun::Off);
        let after_first = snapshot(&mut world);
        let second = import(&mut world, mise, DryRun::Off);
        assert_eq!(snapshot(&mut world), after_first, "{name}");
        assert!(second.files.is_empty(), "{name}: {:?}", second.files);
        assert_eq!(counts(&second).0, 0, "{name}: nothing is translated again");
    }
}

#[test]
fn a_dry_run_writes_nothing_and_reports_what_a_run_writes() {
    for (name, mise, ..) in FIXTURES {
        let mut dry = world(mise);
        let before = snapshot(&mut dry);
        let planned = import(&mut dry, mise, DryRun::On);
        assert_eq!(snapshot(&mut dry), before, "{name}");

        let mut real = world(mise);
        let written = import(&mut real, mise, DryRun::Off);
        assert_eq!(planned.files, written.files, "{name}");
        assert_eq!(planned.tasks, written.tasks, "{name}");
    }
}

#[test]
fn mise_toml_is_never_written() {
    for (name, mise, ..) in FIXTURES {
        let mut world = world(mise);
        import(&mut world, mise, DryRun::Off);
        assert_eq!(text(&mut world, "/w/mise.toml"), mise, "{name}");
    }
    let mut world = world(SMALL);
    import_small(&mut world);
    assert_eq!(text(&mut world, "/w/mise.toml"), SMALL);
}

#[test]
fn the_comments_of_the_root_file_survive_each_import() {
    for (name, mise, ..) in FIXTURES {
        let mut world = world(mise);
        import(&mut world, mise, DryRun::Off);
        let root = text(&mut world, "/w/.urepo/urepo.toml");
        for line in comments(ROOT) {
            assert!(root.contains(&line), "{name}: lost `{line}`");
        }
        assert!(root.starts_with(ROOT), "{name}: the file's own text moved");
    }
}

#[test]
fn the_summary_counts_what_is_translated_and_what_remains() {
    let mut world = world(SMALL);
    let view = import_small(&mut world);
    let summary = &view.summary;
    let ported = view
        .tasks
        .iter()
        .filter(|task| matches!(task.outcome, Outcome::ToPort { .. }))
        .count();
    assert_eq!(summary.tasks_to_port, ported);
    assert_eq!(summary.tools_translated, 1);
    assert_eq!(summary.tools_to_port, 3);
    assert_eq!(summary.tools_missing_from_catalog, ["elixir"]);
    assert_eq!(
        summary.remaining,
        summary.tasks_to_port + summary.tools_to_port + summary.variables_to_port
    );
    assert_eq!(
        summary.closing,
        format!(
            "`mise.toml` can be deleted once the {} entries above are ported",
            summary.remaining
        )
    );
}

#[test]
fn a_second_import_finds_nothing_to_port_that_the_first_did_not() {
    let mut world = world(SMALL);
    let first = import_small(&mut world);
    let second = import_small(&mut world);
    assert_eq!(first.summary.remaining, second.summary.remaining);
    assert!(second.summary.already_present > 0);
    assert_eq!(second.summary.tasks_translated, 0);
}

#[test]
fn a_task_that_belongs_to_no_project_goes_to_the_root_project_at_the_end_of_the_root_file() {
    let mut world = world(SMALL);
    let view = import_small(&mut world);
    let root = text(&mut world, "/w/.urepo/urepo.toml");
    assert!(
        root.contains("\n# from the mise task `loose`\n[task.loose]\nrun = \"cargo run\"\n"),
        "{root}"
    );
    assert!(root.find("[workspace]") < root.find("[task.loose]"));
    let loose = view
        .tasks
        .iter()
        .find(|task| task.task == "loose")
        .expect("the test set it up");
    assert_eq!(loose.address.as_deref(), Some("w:loose"));
}

#[test]
fn a_colon_in_the_name_of_a_root_task_becomes_a_dash_and_the_view_lists_it() {
    let mut world = world(SMALL);
    let view = import_small(&mut world);
    let renamed = view
        .renames
        .iter()
        .find(|rename| rename.task == "policy:docs")
        .expect("the rename is listed");
    assert_eq!(renamed.address, "w:policy-docs");
    assert!(text(&mut world, "/w/.urepo/urepo.toml").contains("[task.policy-docs]"));
}

#[test]
fn two_names_that_map_to_one_address_leave_the_second_to_port() {
    let mut world = world(SMALL);
    let view = import_small(&mut world);
    assert!(reason_of(&view, "policy-docs").contains("already the task that `policy:docs` became"));
}

#[test]
fn a_script_of_another_interpreter_is_written_to_a_file_the_task_runs() {
    let mut world = world(SMALL);
    let view = import_small(&mut world);
    let script = text(&mut world, "/w/tools/tasks/packages-core-script");
    assert_eq!(script, "#!/usr/bin/env bash\necho hi\n");
    assert!(
        world
            .files()
            .metadata("/w/tools/tasks/packages-core-script")
            .expect("the script exists")
            .executable
    );
    let core = text(&mut world, "/w/packages/core/urepo.toml");
    assert!(
        core.contains("run = \"../../tools/tasks/packages-core-script\""),
        "{core}"
    );
    assert!(
        view.files
            .iter()
            .any(|file| file.path == Path::new("tools/tasks/packages-core-script"))
    );
    let root_script = text(&mut world, "/w/tools/tasks/rooted");
    assert!(root_script.starts_with("#!/usr/bin/env bash\n"));
    assert!(text(&mut world, "/w/.urepo/urepo.toml").contains("run = \"tools/tasks/rooted\""));
}

#[test]
fn a_script_for_sh_is_the_run_itself() {
    let mut world = world(SMALL);
    import_small(&mut world);
    let root = text(&mut world, "/w/.urepo/urepo.toml");
    assert!(root.contains("#!/bin/sh"), "{root}");
    assert!(world.files().metadata("/w/tools/tasks/plain").is_none());
}

#[test]
fn a_script_file_that_exists_is_not_overwritten() {
    let mut world = world(SMALL);
    world.files_mut().write("/w/tools/tasks/rooted", "mine\n");
    let view = import_small(&mut world);
    assert!(reason_of(&view, "rooted").contains("already a file"));
    assert_eq!(text(&mut world, "/w/tools/tasks/rooted"), "mine\n");
}

#[test]
fn a_task_that_only_runs_other_tasks_runs_nothing_after_them_and_is_never_cached() {
    let mut world = world(SMALL);
    import_small(&mut world);
    let core = text(&mut world, "/w/packages/core/urepo.toml");
    assert!(
        core.contains(
            "[task.everything]\nrun = \"true\"\nafter = [\"test\", \"lint\"]\ncache = false\n"
        ),
        "{core}"
    );
}

#[test]
fn a_mise_run_after_a_command_becomes_urepo_task_run_at_that_position() {
    let mut world = world(SMALL);
    import_small(&mut world);
    let core = text(&mut world, "/w/packages/core/urepo.toml");
    assert!(
        core.contains("\"cargo build\",\n  \"urepo task run packages/core:test\","),
        "{core}"
    );
}

#[test]
fn each_key_urepo_cannot_express_says_what_to_do_instead() {
    let mut world = world(SMALL);
    let view = import_small(&mut world);
    assert!(
        reason_of(&view, "packages:core:with-tools")
            .contains("pin the tool in the project's `[tools]`")
    );
    assert!(reason_of(&view, "packages:core:after").contains("depends_post"));
    assert!(reason_of(&view, "packages:core:waiting").contains("use `after`"));
    assert!(reason_of(&view, "packages:core:with-env").contains("`[env]`"));
}

#[test]
fn comments_and_keys_of_existing_files_stay() {
    let mut world = world(SMALL);
    world.files_mut().write(
        "/w/packages/core/urepo.toml",
        "# the core, as its team wrote it\n[project]\nname = \"packages/core\" # the name\n\n[env]\nKEEP = \"yes\"\n",
    );
    import_small(&mut world);
    let file = text(&mut world, "/w/packages/core/urepo.toml");
    assert!(file.starts_with("# the core, as its team wrote it\n[project]\nname = \"packages/core\" # the name\n\n[env]\nKEEP = \"yes\"\n"), "{file}");
    assert!(file.contains("[task.test]"));
    assert!(text(&mut world, "/w/.urepo/urepo.toml").starts_with(ROOT));
}

#[test]
fn tools_follow_the_catalog_and_pins_are_exact() {
    let mut world = world(SMALL);
    let view = import_small(&mut world);
    let tool = |name: &str| {
        view.tools
            .iter()
            .find(|tool| tool.tool == name)
            .expect("the test set it up")
    };
    assert!(matches!(tool("node").outcome, Outcome::Translated { .. }));
    let reason = |name: &str| match &tool(name).outcome {
        Outcome::ToPort { reason } => reason.clone(),
        other => panic!("{name}: {other:?}"),
    };
    assert!(reason("rust").contains("rustup"));
    assert!(reason("elixir").contains("catalog"));
    assert!(reason("go").contains("exact"));
    assert!(text(&mut world, "/w/.urepo/urepo.toml").contains("node = \"22.1.0\""));
}

#[test]
fn variables_take_plain_values_and_the_value_of_a_vars_entry() {
    let mut world = world(SMALL);
    let view = import_small(&mut world);
    let variable = |name: &str| {
        &view
            .variables
            .iter()
            .find(|item| item.variable == name)
            .expect("the test set it up")
            .outcome
    };
    assert!(matches!(variable("MODE"), Outcome::Translated { .. }));
    assert!(
        matches!(variable("LOCATION"), Outcome::ToPort { reason } if reason.contains("relative"))
    );
    assert!(text(&mut world, "/w/.urepo/urepo.toml").contains("MODE = \"--locked\""));
}

#[test]
fn a_task_is_translated_exactly_or_left_out_for_a_reason() {
    let mut world = world(SMALL);
    let view = import_small(&mut world);
    let file = text(&mut world, "/w/packages/core/urepo.toml");
    let core: urepo_core::config::ProjectFile =
        urepo_core::config::ProjectFile::parse(&file).expect("the file loads");
    let table = |name: &str| match core.tasks.get(&name.parse().expect("the test set it up")) {
        Some(urepo_core::config::TaskEntry::Defined(table)) => table.clone(),
        other => panic!("{name}: {other:?}"),
    };
    let test = table("test");
    assert_eq!(test.run, ["cargo test --locked"]);
    assert_eq!(test.description.as_deref(), Some("Tests"));
    assert_eq!(
        test.inputs.as_ref().expect("the test set it up")[0].to_string(),
        "src/**"
    );
    assert_eq!(
        test.outputs.as_deref(),
        Some(&["target/report".to_owned()][..])
    );
    let lint = table("lint");
    assert_eq!(lint.run, ["cargo clippy"]);
    assert_eq!(
        lint.after.as_ref().expect("the test set it up")[0].to_string(),
        "test"
    );
    assert_eq!(table("multi").run, ["cargo fmt\ncargo test"]);
    assert_eq!(table("aliased").confirm.as_deref(), Some("Build the docs?"));

    assert!(reason_of(&view, "packages:core:slow").contains("run_windows"));
    assert!(reason_of(&view, "packages:core:with-env").contains("environment"));
    assert!(reason_of(&view, "packages:core:arg").contains("template"));
    assert!(matches!(
        outcome_of(&view, "packages:nowhere:test"),
        Outcome::Translated { .. }
    ));
}

#[test]
fn a_task_that_needs_a_task_to_port_by_hand_is_to_port_by_hand() {
    let mut world = world(SMALL);
    let view = import_small(&mut world);
    assert!(
        reason_of(&view, "packages:core:needs-slow")
            .contains("`packages:core:slow`, which is to port by hand")
    );
    assert!(reason_of(&view, "packages:core:wide").contains("to port by hand"));
}

#[test]
fn notes_list_what_is_not_carried_when_it_does_not_change_the_task() {
    let mut world = world(SMALL);
    let view = import_small(&mut world);
    let aliased = view
        .tasks
        .iter()
        .find(|task| task.task == "packages:core:aliased")
        .expect("the test set it up");
    assert_eq!(
        aliased.notes,
        [
            "`alias` is not carried: urepo has no such key",
            "`hide` is not carried: urepo has no such key"
        ]
    );
}

#[test]
fn a_command_that_names_a_path_of_the_root_is_left_out_when_the_task_changes_folder() {
    let mut world = world(
        "[tasks]\n\"packages:core:check\" = { run = \"python3 tools/check.py\" }\n\"packages:core:plain\" = { run = \"python3 -m check\" }\n",
    );
    world.files_mut().write("/w/tools/check.py", "print()");
    let projects = vec!["packages/core".to_owned()];
    let request = small_request(&projects, &[], DryRun::Off);
    let view = world
        .run(async |sys| import::mise(&session::at(sys, Path::new(WORKSPACE)), &request))
        .finished()
        .expect("the test set it up")
        .expect("the test set it up");
    assert!(reason_of(&view, "packages:core:check").contains("tools/check.py"));
    assert!(matches!(
        outcome_of(&view, "packages:core:plain"),
        Outcome::Translated { .. }
    ));
}

#[test]
fn dir_names_the_project_of_a_task() {
    let mut world = world("[tasks.console]\ndir = \"apps/console\"\nrun = \"npx vite\"\n");
    let projects = vec!["apps/console".to_owned()];
    let request = small_request(&projects, &[], DryRun::Off);
    let view = world
        .run(async |sys| import::mise(&session::at(sys, Path::new(WORKSPACE)), &request))
        .finished()
        .expect("the test set it up")
        .expect("the test set it up");
    assert!(matches!(
        outcome_of(&view, "console"),
        Outcome::Translated { .. }
    ));
    assert!(text(&mut world, "/w/apps/console/urepo.toml").contains("[task.console]"));
}

#[test]
fn the_mise_toml_of_a_project_folder_fills_that_project() {
    let mut world = world("[tools]\nnode = \"22.1.0\"\n");
    world.files_mut().write(
        "/w/apps/api/mise.toml",
        "[tools]\nuv = \"0.10.9\"\n[env]\nPORT = \"1\"\n[tasks.test]\nrun = \"pytest\"\n",
    );
    let projects = vec!["apps/api".to_owned()];
    let folders = vec!["apps/api".to_owned()];
    let tools = known_tools();
    let request = ConfigImportRequest {
        folders: &folders,
        ..small_request(&projects, &tools, DryRun::Off)
    };
    let view = world
        .run(async |sys| import::mise(&session::at(sys, Path::new(WORKSPACE)), &request))
        .finished()
        .expect("the test set it up")
        .expect("the test set it up");
    let file = text(&mut world, "/w/apps/api/urepo.toml");
    assert!(file.contains("[tools]\nuv = \"0.10.9\""), "{file}");
    assert!(file.contains("PORT = \"1\""));
    assert!(file.contains("[task.test]"));
    assert!(text(&mut world, "/w/apps/api/mise.toml").contains("[tasks.test]"));
    assert!(
        view.tasks
            .iter()
            .any(|task| task.source == Path::new("apps/api/mise.toml"))
    );
    assert_loads_projects(&mut world, &["apps/api"]);
}

fn assert_loads_projects(world: &mut World, folders: &[&str]) {
    world
        .run(async |sys| {
            let configuration =
                Configuration::load(sys, Path::new(WORKSPACE), &[]).expect("the root file loads");
            for folder in folders {
                configuration
                    .load_project(sys, Path::new(folder))
                    .expect("the project file loads");
            }
        })
        .finished()
        .expect("the run finishes");
}

#[test]
fn script_files_and_other_tables_are_listed() {
    let mut world = world("[settings]\nexperimental = true\n");
    world
        .files_mut()
        .write("/w/mise-tasks/deploy", "#!/bin/sh\n");
    world
        .files_mut()
        .write("/w/mise-tasks/db/reset", "#!/bin/sh\n");
    let view = import_small_with(&mut world, &[]);
    let names: Vec<&str> = view.tasks.iter().map(|task| task.task.as_str()).collect();
    assert_eq!(names, ["db:reset", "deploy"]);
    assert!(
        view.tasks
            .iter()
            .all(|task| matches!(task.outcome, Outcome::ToPort { .. }))
    );
    assert_eq!(view.ignored[0].table, "settings");
}

fn import_small_with(world: &mut World, projects: &[String]) -> ConfigImportView {
    let request = small_request(projects, &[], DryRun::Off);
    world
        .run(async |sys| import::mise(&session::at(sys, Path::new(WORKSPACE)), &request))
        .finished()
        .expect("the test set it up")
        .expect("the test set it up")
}

#[test]
fn an_import_that_would_leave_a_file_unreadable_writes_nothing() {
    let mut world = world(SMALL);
    world
        .files_mut()
        .write("/w/packages/core/urepo.toml", "[task.broken]\nspeed = 3\n");
    let before = snapshot(&mut world);
    let projects = vec!["packages/core".to_owned()];
    let tools = known_tools();
    let request = small_request(&projects, &tools, DryRun::Off);
    let error = world
        .run(async |sys| import::mise(&session::at(sys, Path::new(WORKSPACE)), &request))
        .finished()
        .expect("the test set it up")
        .expect_err("the import is refused");
    assert!(
        error
            .to_string()
            .replace('\\', "/")
            .contains("packages/core/urepo.toml"),
        "{error}"
    );
    assert_eq!(snapshot(&mut world), before);
}

#[test]
fn a_missing_mise_toml_is_an_error_that_names_it() {
    let mut world = World::new(1);
    world.files_mut().write("/w/.urepo/urepo.toml", ROOT);
    let request = small_request(&[], &[], DryRun::Off);
    let error = world
        .run(async |sys| import::mise(&session::at(sys, Path::new(WORKSPACE)), &request))
        .finished()
        .expect("the test set it up")
        .expect_err("the import is refused");
    assert_eq!(
        error.to_string().replace('\\', "/"),
        "/w/mise.toml does not exist"
    );
}

#[test]
fn a_comment_above_each_new_table_says_where_it_came_from() {
    let mut world = world(SMALL);
    import_small(&mut world);
    let root = text(&mut world, "/w/.urepo/urepo.toml");
    assert!(
        root.contains("# the version of each tool every project uses\n[tools]"),
        "{root}"
    );
    assert!(root.contains("# variables given to every task\n[env]"));
    let core = text(&mut world, "/w/packages/core/urepo.toml");
    assert!(
        core.starts_with("# from the mise task `packages:core:test`\n[task.test]"),
        "{core}"
    );
}

#[test]
fn a_kill_at_any_step_leaves_each_file_as_it_was_or_as_it_becomes() {
    let mut complete = world(SMALL);
    import_small(&mut complete);
    let steps = complete.trace().len();
    let finished = snapshot(&mut complete);
    let mut started = world(SMALL);
    let begun = snapshot(&mut started);
    for step in 0..steps {
        let mut world = world(SMALL);
        world.set_faults(Faults {
            kill: Kill::AtStep(step as u64),
            ..Faults::NONE
        });
        let projects = vec!["packages/core".to_owned()];
        let tools = known_tools();
        let request = small_request(&projects, &tools, DryRun::Off);
        world.run(async |sys| import::mise(&session::at(sys, Path::new(WORKSPACE)), &request));
        for (path, bytes) in snapshot(&mut world) {
            let old = begun
                .iter()
                .find(|(other, _)| *other == path)
                .map(|(_, bytes)| bytes);
            let new = finished
                .iter()
                .find(|(other, _)| *other == path)
                .map(|(_, bytes)| bytes);
            assert!(
                old == Some(&bytes) || new == Some(&bytes) || path.ends_with(urepo_sys::PARTIAL),
                "step {step}: {path} is half written"
            );
        }
    }
}

#[test]
fn the_view_serializes_with_its_version_first() {
    let mut world = world(SMALL);
    let view = import_small(&mut world);
    let json = serde_json::to_string(&view).expect("the view serializes");
    assert!(json.starts_with("{\"v\":1,\"dry_run\":false"), "{json}");
    assert!(json.contains("\"outcome\":\"translated\""));
}

#[test]
fn a_variable_of_vars_may_name_others_and_a_cycle_is_not_replaced() {
    let mise = r#"
[vars]
docker = "docker"
compose = "{{vars.docker}} compose"
hub = "{{vars.compose}} --profile hub"
first = "{{vars.second}}"
second = "{{vars.first}}"

[env]
HUB = "{{vars.hub}}"
LOOP = "{{vars.first}}"
"#;
    let mut world = world(mise);
    let view = import(&mut world, mise, DryRun::Off);
    let variable = |name: &str| {
        &view
            .variables
            .iter()
            .find(|item| item.variable == name)
            .expect("the test set it up")
            .outcome
    };
    assert!(matches!(variable("HUB"), Outcome::Translated { .. }));
    assert!(matches!(variable("LOOP"), Outcome::ToPort { .. }));
    assert!(
        text(&mut world, "/w/.urepo/urepo.toml").contains("HUB = \"docker compose --profile hub\"")
    );
}
