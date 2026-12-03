//! The rules of §3 and §8 that a file, or a file against another, must keep,
//! one test each.

use std::path::{Path, PathBuf};

use crate::support::world::in_world;
use urepo_core::config::{
    Checksum, ConfigError, Configuration, LockFile, LockedArchive, LockedUrepo, PlatformChecksum,
    ProjectFile, RootFile, TaskEntry,
};
use urepo_core::model::ExtensionName;
use urepo_core::{ExitStatus, Fault};

const WORKSPACE: &str = "[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\n";

/// The messages of the problems of a root file made of `WORKSPACE` and `rest`.
fn root_problems(rest: &str) -> Vec<String> {
    let source = format!("{WORKSPACE}{rest}");
    RootFile::parse(&source)
        .err()
        .unwrap_or_default()
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// The messages of the problems of a project file.
fn project_problems(source: &str) -> Vec<String> {
    ProjectFile::parse(source)
        .err()
        .unwrap_or_default()
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// Whether one of `problems` contains `text`.
fn mentions(problems: &[String], text: &str) -> bool {
    problems.iter().any(|problem| problem.contains(text))
}

fn builtins() -> Vec<ExtensionName> {
    vec![
        "cargo".parse().expect("a valid name"),
        "uv".parse().expect("a valid name"),
    ]
}

/// A root file with a chain dev, qa, prod, where prod needs one approval.
const CHAIN: &str = r#"
[environment.dev]
source = "main"
auto = true

[environment.qa]
after = "dev"

[environment.prod]
after = "qa"
approvals = 1
approvers = ["felipe"]
"#;

/// The messages of the problems of a project file checked against a root
/// file with `CHAIN`.
fn checked_project_problems(source: &str) -> Vec<String> {
    let root = format!("{WORKSPACE}extensions = [\"cargo\"]\n{CHAIN}");
    in_world(&[("/w/.urepo/urepo.toml", root.as_str())], async |sys| {
        let configuration =
            Configuration::load(sys, Path::new("/w"), &builtins()).expect("the root file is valid");
        configuration
            .check_project(source)
            .err()
            .unwrap_or_default()
            .iter()
            .map(ToString::to_string)
            .collect()
    })
}

/// The messages of the problems of a root file with `CHAIN` and `rest`, which
/// may hold the tables of a project, each with its file and line.
fn checked_root_problems(rest: &str) -> Vec<String> {
    let root = format!("{WORKSPACE}extensions = [\"cargo\"]\n{CHAIN}{rest}");
    in_world(&[("/w/.urepo/urepo.toml", root.as_str())], async |sys| {
        let (files, _) = Configuration::check_and_load(sys, Path::new("/w"), &builtins())
            .expect("the workspace reads");
        files
            .iter()
            .flat_map(|file| {
                file.problems.iter().map(move |problem| {
                    let line = problem.line.unwrap_or_default();
                    format!("{}:{line}: {}", file.path.display(), problem.message)
                })
            })
            .collect()
    })
}

#[test]
fn a_chain_has_exactly_one_source() {
    let none = root_problems("[environment.dev]\nauto = true\n");
    assert!(
        mentions(&none, "exactly one environment names the branch"),
        "{none:?}"
    );
    let two =
        root_problems("[environment.a]\nsource = \"main\"\n[environment.b]\nsource = \"next\"\n");
    assert!(
        mentions(&two, "only one environment has a `source`"),
        "{two:?}"
    );
}

#[test]
fn an_environment_names_a_source_or_an_after_not_both() {
    let both = root_problems("[environment.a]\nsource = \"main\"\nafter = \"a\"\n");
    assert!(mentions(&both, "follows no other"), "{both:?}");
}

#[test]
fn after_names_an_existing_environment() {
    let problems =
        root_problems("[environment.dev]\nsource = \"main\"\n[environment.qa]\nafter = \"dve\"\n");
    assert_eq!(
        problems,
        ["`environment.qa.after`: `dve` names no environment"]
    );
}

#[test]
fn two_environments_cannot_follow_the_same_one() {
    let problems = root_problems(
        "[environment.dev]\nsource = \"main\"\n[environment.qa]\nafter = \"dev\"\n[environment.staging]\nafter = \"dev\"\n",
    );
    assert!(mentions(&problems, "already follows `dev`"), "{problems:?}");
}

#[test]
fn environments_that_follow_each_other_form_a_cycle() {
    let problems = root_problems(
        "[environment.dev]\nsource = \"main\"\n[environment.a]\nafter = \"b\"\n[environment.b]\nafter = \"a\"\n",
    );
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(mentions(&problems, "form a cycle"), "{problems:?}");
}

#[test]
fn the_first_environment_has_nothing_to_soak_in() {
    let problems = root_problems("[environment.dev]\nsource = \"main\"\nsoak = \"1d\"\n");
    assert!(mentions(&problems, "environment.dev.soak"), "{problems:?}");
}

#[test]
fn only_the_environment_with_a_source_says_its_branch_takes_pushes() {
    let problems = root_problems(
        "[environment.dev]\nsource = \"main\"\npushes = true\n[environment.qa]\nafter = \"dev\"\npushes = true\n",
    );
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(mentions(&problems, "environment.qa.pushes"), "{problems:?}");
}

#[test]
fn an_environment_that_needs_approvals_names_its_approvers() {
    let problems = root_problems("[environment.dev]\nsource = \"main\"\napprovals = 2\n");
    assert!(
        mentions(
            &problems,
            "`environment.dev.approvers`: approvals need approvers"
        ),
        "{problems:?}"
    );
}

#[test]
fn approvals_without_approvers_are_reported_once_where_they_are_set() {
    let problems = checked_root_problems(
        "[environment.stage]\nafter = \"prod\"\napprovals = 2\n[release.stage]\napply = \"x\"\n",
    );
    let approvers: Vec<&String> = problems
        .iter()
        .filter(|problem| problem.contains("approvals need approvers"))
        .collect();
    assert_eq!(approvers.len(), 1, "{problems:?}");
    assert!(
        approvers[0].contains("environment.stage.approvers"),
        "{problems:?}"
    );
    let own = checked_root_problems("[release.prod]\napply = \"x\"\napprovers = []\n");
    assert!(mentions(&own, "release.prod.approvers"), "{own:?}");
}

#[test]
fn a_contract_binds_at_least_two_projects() {
    let one = root_problems("[contract.api]\npaths = [\"api/**\"]\nbinds = [\"hub\"]\n");
    assert!(mentions(&one, "binds at least two projects"), "{one:?}");
    let repeated =
        root_problems("[contract.api]\npaths = [\"api/**\"]\nbinds = [\"hub\", \"hub\"]\n");
    assert!(
        mentions(&repeated, "binds at least two projects"),
        "{repeated:?}"
    );
    let required = root_problems("[contract.api]\npaths = [\"api/**\"]\n");
    assert!(
        mentions(&required, "`contract.api.binds` is required"),
        "{required:?}"
    );
}

#[test]
fn rust_is_not_a_tool_of_the_tools_table() {
    let problems = root_problems("[tools]\nrust = \"1.94.0\"\n");
    assert!(mentions(&problems, "rust-toolchain.toml"), "{problems:?}");
}

#[test]
fn a_tool_version_is_exact() {
    let problems = root_problems("[tools]\nnode = \"^24\"\n");
    assert!(mentions(&problems, "`tools.node`"), "{problems:?}");
}

#[test]
fn a_root_is_a_relative_folder_path() {
    let problems = root_problems("roots = [\"/abs\", \"apps/\", \"../up\", \"apps\"]\n");
    assert_eq!(problems.len(), 3, "{problems:?}");
}

#[test]
fn an_extension_is_enabled_once() {
    let problems = root_problems("extensions = [\"cargo\", \"cargo\"]\n");
    assert!(
        mentions(&problems, "each extension is named once"),
        "{problems:?}"
    );
}

#[test]
fn a_window_closes_at_another_time_than_it_opens() {
    let window = "[environment.dev]\nsource = \"main\"\nwindow = { days = [\"sat\"], from = \"01:00\", to = \"01:00\", zone = \"UTC\" }\n";
    let problems = root_problems(window);
    assert!(
        mentions(&problems, "environment.dev.window.to"),
        "{problems:?}"
    );
}

#[test]
fn a_window_names_each_day_once_and_a_real_time() {
    let window = "[environment.dev]\nsource = \"main\"\nwindow = { days = [\"sat\", \"sat\", \"caturday\"], from = \"25:00\", to = \"01:00\", zone = \"New York\" }\n";
    let problems = root_problems(window);
    assert!(
        mentions(&problems, "`caturday` is not a valid day"),
        "{problems:?}"
    );
    assert!(
        mentions(&problems, "`25:00` is not a valid time"),
        "{problems:?}"
    );
    assert!(mentions(&problems, "IANA time zone"), "{problems:?}");
}

#[test]
fn a_window_states_all_four_keys() {
    let window =
        "[environment.dev]\nsource = \"main\"\nwindow = { days = [\"sat\"], from = \"01:00\" }\n";
    let problems = root_problems(window);
    assert!(
        mentions(&problems, "`environment.dev.window.to` is required"),
        "{problems:?}"
    );
    assert!(
        mentions(&problems, "`environment.dev.window.zone` is required"),
        "{problems:?}"
    );
}

#[test]
fn run_is_a_command_or_a_list_of_commands() {
    assert!(project_problems("[task.a]\nrun = \"make\"\n").is_empty());
    assert!(project_problems("[task.a]\nrun = [\"make\", \"make test\"]\n").is_empty());
    let empty = project_problems("[task.a]\nrun = []\n");
    assert!(mentions(&empty, "`task.a.run`"), "{empty:?}");
    let blank = project_problems("[task.a]\nrun = [\"make\", \" \"]\n");
    assert!(mentions(&blank, "`task.a.run`"), "{blank:?}");
    // A project file's table without `run` extends the inferred task of its name.
    assert!(project_problems("[task.a]\ncache = false\n").is_empty());
    let file = ProjectFile::parse("[task.a]\ncache = false\n").unwrap();
    assert!(matches!(
        file.tasks[&"a".parse().unwrap()],
        TaskEntry::Extended(_)
    ));
}

#[test]
fn a_task_uses_at_least_one_processor() {
    let problems = project_problems("[task.a]\nrun = \"make\"\ncpus = 0\n");
    assert!(mentions(&problems, "`task.a.cpus`"), "{problems:?}");
}

#[test]
fn a_task_runs_on_host_or_any_platform() {
    let problems = project_problems("[task.a]\nrun = \"make\"\nplatform = \"linux\"\n");
    assert!(mentions(&problems, "\"host\" or \"any\""), "{problems:?}");
}

#[test]
fn false_removes_an_inferred_task_and_true_is_refused() {
    let file = ProjectFile::parse("task.lint = false\n").unwrap();
    assert_eq!(file.tasks[&"lint".parse().unwrap()], TaskEntry::Removed);
    let problems = project_problems("task.lint = true\n");
    assert!(mentions(&problems, "`false` to remove"), "{problems:?}");
}

#[test]
fn a_release_table_without_use_needs_apply() {
    let problems = project_problems("[release.prod]\napprovals = 1\n");
    assert!(
        mentions(&problems, "`release.prod.apply` is required"),
        "{problems:?}"
    );
    assert!(project_problems("[release.prod]\nuse = \"github\"\n").is_empty());
}

#[test]
fn a_rollout_names_each_instance_once_among_the_instances() {
    let unknown = project_problems(
        "[release.prod]\napply = \"x\"\ninstances = [\"a\", \"b\"]\nrollout = [[\"a\"], [\"c\"]]\n",
    );
    assert!(
        mentions(&unknown, "`c` is not one of `instances`"),
        "{unknown:?}"
    );
    let twice = project_problems(
        "[release.prod]\napply = \"x\"\ninstances = [\"a\"]\nrollout = [[\"a\"], [\"*\", \"a\"]]\n",
    );
    assert!(mentions(&twice, "more than one place"), "{twice:?}");
    let unnamed = project_problems("[release.prod]\napply = \"x\"\nrollout = [[\"a\"]]\n");
    assert!(mentions(&unnamed, "one unnamed instance"), "{unnamed:?}");
    let empty = project_problems("[release.prod]\napply = \"x\"\nrollout = [[]]\n");
    assert!(mentions(&empty, "every wave"), "{empty:?}");
}

#[test]
fn a_release_table_names_an_environment_of_the_root_file() {
    let problems = checked_project_problems("[release.staging]\napply = \"x\"\n");
    assert!(
        mentions(&problems, "`staging` names no environment"),
        "{problems:?}"
    );
}

#[test]
fn a_release_table_after_names_an_earlier_environment() {
    assert!(
        checked_project_problems("[release.prod]\napply = \"x\"\nafter = \"dev\"\n").is_empty()
    );
    let later = checked_project_problems("[release.qa]\napply = \"x\"\nafter = \"prod\"\n");
    assert!(
        mentions(&later, "not an environment before `qa`"),
        "{later:?}"
    );
}

#[test]
fn a_release_table_uses_an_enabled_extension() {
    let problems = checked_project_problems("[release.prod]\nuse = \"uv\"\n");
    assert!(
        mentions(&problems, "`uv` is not an enabled extension"),
        "{problems:?}"
    );
}

#[test]
fn a_release_table_that_empties_the_approvers_needs_no_approvals() {
    let problems = checked_project_problems("[release.prod]\napply = \"x\"\napprovers = []\n");
    assert!(
        mentions(&problems, "`release.prod.approvers`"),
        "{problems:?}"
    );
    assert!(
        checked_project_problems("[release.prod]\napply = \"x\"\napprovals = 0\napprovers = []\n")
            .is_empty()
    );
}

#[test]
fn every_problem_of_a_file_is_reported_at_once() {
    let problems =
        root_problems("[store]\nkeep = \"lots\"\nremot = \"s3://x\"\n[tools]\nnode = 24\n");
    assert_eq!(problems.len(), 3, "{problems:?}");
}

#[test]
fn an_unknown_key_names_the_file_the_line_and_the_nearest_key() {
    let source = "[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\nextension = [\"cargo\"]\n";
    in_world(&[("/w/.urepo/urepo.toml", source)], async |sys| {
        let error = Configuration::load(sys, Path::new("/w"), &builtins()).unwrap_err();
        assert_eq!(
            error.to_string(),
            ".urepo/urepo.toml:4: unknown key `workspace.extension`; the nearest known key is `extensions`"
        );
        assert_eq!(error.exit_status(), ExitStatus::Invalid);
    })
}

#[test]
fn a_file_that_is_not_toml_reports_its_line() {
    let problems = RootFile::parse("[workspace]\nname = \"cloud\nurepo = 1\n").unwrap_err();
    assert_eq!(problems[0].line, Some(2));
    assert!(problems[0].to_string().starts_with("not valid TOML"));
}

#[test]
fn the_workspace_is_the_nearest_folder_above_with_a_workspace_table() {
    in_world(
        &[
            ("/w/.urepo/urepo.toml", WORKSPACE),
            ("/w/apps/hub/urepo.toml", "[project]\nname = \"hub\"\n"),
        ],
        async |sys| {
            let folder = Configuration::find_workspace(sys, Path::new("/w/apps/hub/src")).unwrap();
            assert_eq!(folder, PathBuf::from("/w"));
        },
    )
}

#[test]
fn a_folder_with_no_workspace_above_it_is_an_error() {
    in_world(&[("/w/apps/hub/urepo.toml", "[project]\n")], async |sys| {
        let error = Configuration::find_workspace(sys, Path::new("/w/apps/hub")).unwrap_err();
        assert!(matches!(error, ConfigError::NoWorkspace { .. }), "{error}");
    })
}

/// A workspace whose root file is still `urepo.toml` at its root fails
/// loudly, and says where the file lives now.
#[test]
fn a_root_file_in_the_old_place_is_an_error_that_names_the_new_one() {
    in_world(
        &[
            ("/w/urepo.toml", WORKSPACE),
            ("/w/apps/hub/urepo.toml", "[project]\nname = \"hub\"\n"),
        ],
        async |sys| {
            let error = Configuration::find_workspace(sys, Path::new("/w/apps/hub")).unwrap_err();
            assert_eq!(
                error,
                ConfigError::OldLayout {
                    path: PathBuf::from("/w/urepo.toml")
                }
            );
            assert!(error.to_string().contains(".urepo/urepo.toml"), "{error}");
            assert_eq!(error.exit_status(), ExitStatus::Invalid);
        },
    )
}

/// The root of a workspace holds no `urepo.toml`, so one beside the root
/// file is refused as left behind, whatever it holds.
#[test]
fn a_root_with_a_urepo_toml_beside_the_root_file_is_an_error() {
    in_world(
        &[
            ("/w/.urepo/urepo.toml", WORKSPACE),
            ("/w/urepo.toml", "[project]\nname = \"w\"\n"),
        ],
        async |sys| {
            let error = Configuration::find_workspace(sys, Path::new("/w")).unwrap_err();
            assert!(matches!(error, ConfigError::OldLayout { .. }), "{error}");
        },
    )
}

/// `.urepo` is never a root, so `urepo` run inside it finds the workspace
/// that holds it.
#[test]
fn the_workspace_is_found_from_inside_its_urepo_folder() {
    in_world(&[("/w/.urepo/urepo.toml", WORKSPACE)], async |sys| {
        let folder = Configuration::find_workspace(sys, Path::new("/w/.urepo/releases")).unwrap();
        assert_eq!(folder, PathBuf::from("/w"));
    })
}

#[test]
fn a_local_extension_cannot_take_a_built_in_name() {
    in_world(
        &[
            ("/w/.urepo/urepo.toml", WORKSPACE),
            (
                "/w/.urepo/extensions/cargo.toml",
                "[extension]\nname = \"cargo\"\nschema = 1\n",
            ),
        ],
        async |sys| {
            let error = Configuration::load(sys, Path::new("/w"), &builtins()).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("is the name of a built-in extension"),
                "{error}"
            );
        },
    )
}

#[test]
fn a_local_extension_is_named_as_its_file() {
    in_world(
        &[
            ("/w/.urepo/urepo.toml", WORKSPACE),
            (
                "/w/.urepo/extensions/cmake.toml",
                "[extension]\nname = \"make\"\nschema = 1\n",
            ),
        ],
        async |sys| {
            let error = Configuration::load(sys, Path::new("/w"), &builtins()).unwrap_err();
            assert!(
                error.to_string().contains("differs from the file's name"),
                "{error}"
            );
        },
    )
}

#[test]
fn an_enabled_extension_is_built_in_or_local() {
    let root = format!("{WORKSPACE}extensions = [\"cargo\", \"cmake\", \"bazel\"]\n");
    in_world(
        &[
            ("/w/.urepo/urepo.toml", root.as_str()),
            (
                "/w/.urepo/extensions/cmake.toml",
                "[extension]\nname = \"cmake\"\nschema = 1\n",
            ),
        ],
        async |sys| {
            let error = Configuration::load(sys, Path::new("/w"), &builtins()).unwrap_err();
            assert_eq!(
                error.to_string(),
                ".urepo/urepo.toml:1: `workspace.extensions`: `bazel` is neither built in nor a file in .urepo/extensions"
            );
        },
    )
}

#[test]
fn a_nested_project_has_a_nested_release_file() {
    let root = format!("{WORKSPACE}{CHAIN}");
    in_world(
        &[
            ("/w/.urepo/urepo.toml", root.as_str()),
            (
                "/w/.urepo/releases/prod/hub/api.toml",
                "commit = \"7c1e0d4a9b1f\"\n",
            ),
        ],
        async |sys| {
            let configuration = Configuration::load(sys, Path::new("/w"), &builtins()).unwrap();
            assert_eq!(configuration.releases[0].project.as_str(), "hub/api");
        },
    )
}

#[test]
fn a_release_file_names_an_environment_that_takes_files() {
    let root = format!("{WORKSPACE}{CHAIN}");
    in_world(
        &[
            ("/w/.urepo/urepo.toml", root.as_str()),
            (
                "/w/.urepo/releases/dev/hub.toml",
                "commit = \"7c1e0d4a9b1f\"\n",
            ),
            (
                "/w/.urepo/releases/stage/hub.toml",
                "commit = \"7c1e0d4a9b1f\"\n",
            ),
            ("/w/.urepo/releases/prod/notes.md", "draft"),
        ],
        async |sys| {
            let (files, _) = Configuration::check_and_load(sys, Path::new("/w"), &builtins())
                .expect("the workspace reads");
            let messages: Vec<String> = files
                .iter()
                .flat_map(|file| {
                    file.problems
                        .iter()
                        .map(move |problem| format!("{}: {}", file.path.display(), problem.message))
                })
                .collect();
            assert_eq!(messages.len(), 3, "{messages:?}");
            assert!(
                mentions(&messages, "releases every passing commit"),
                "{messages:?}"
            );
            assert!(
                mentions(&messages, "`stage` names no environment"),
                "{messages:?}"
            );
            assert!(
                mentions(&messages, "notes.md: only a release file"),
                "{messages:?}"
            );
        },
    )
}

#[test]
fn a_root_file_without_project_tables_holds_no_project() {
    let root = RootFile::parse(&format!("{WORKSPACE}{CHAIN}")).unwrap();
    assert_eq!(root.project, None);
}

#[test]
fn any_project_table_makes_the_root_file_hold_a_project() {
    let removed = RootFile::parse(&format!("{WORKSPACE}[task]\nlint = false\n")).unwrap();
    let project = removed.project.expect("a task entry is a project table");
    assert_eq!(project.tasks.len(), 1);
    let named = RootFile::parse(&format!("{WORKSPACE}[project]\nname = \"tally\"\n")).unwrap();
    let table = named.project.unwrap().project.unwrap();
    assert_eq!(table.name.unwrap().as_str(), "tally");
}

#[test]
fn a_root_file_reads_its_project_tables_as_a_project_file_does() {
    let empty = root_problems("[task.a]\nrun = []\n");
    assert!(mentions(&empty, "`task.a.run`"), "{empty:?}");
    let removed = root_problems("[task]\nlint = true\n");
    assert!(mentions(&removed, "`false` to remove"), "{removed:?}");
    let depends = root_problems("[project]\ndepends = [\"bad name\"]\n");
    assert!(mentions(&depends, "`project.depends`"), "{depends:?}");
    let tables = root_problems("[tasks.a]\nrun = \"x\"\n");
    assert_eq!(
        tables,
        ["unknown key `tasks`; the nearest known key is `task`"]
    );
}

#[test]
fn an_unknown_key_of_a_root_task_names_the_file_and_the_line() {
    let source = format!("{WORKSPACE}[task.test]\nrun = \"cargo test\"\nrnu = \"x\"\n");
    in_world(&[("/w/.urepo/urepo.toml", source.as_str())], async |sys| {
        let error = Configuration::load(sys, Path::new("/w"), &builtins()).unwrap_err();
        assert_eq!(
            error.to_string(),
            ".urepo/urepo.toml:6: unknown key `task.test.rnu`; the nearest known key is `run`"
        );
    })
}

#[test]
fn a_release_table_of_the_root_follows_the_rules_of_any_release_table() {
    let required = root_problems("[release.prod]\napprovals = 1\n");
    assert!(
        mentions(&required, "`release.prod.apply` is required"),
        "{required:?}"
    );
    assert_eq!(
        checked_root_problems("[release.prod]\napply = \"x\"\nafter = \"qa\"\n"),
        Vec::<String>::new()
    );
    let problems = checked_root_problems(
        "[release.staging]\napply = \"x\"\n[release.qa]\napply = \"x\"\nafter = \"prod\"\n[release.prod]\nuse = \"uv\"\n",
    );
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(
        mentions(
            &problems,
            ".urepo/urepo.toml:17: `release.staging`: `staging` names no environment"
        ),
        "{problems:?}"
    );
    assert!(
        mentions(&problems, "not an environment before `qa`"),
        "{problems:?}"
    );
    assert!(
        mentions(&problems, "`uv` is not an enabled extension"),
        "{problems:?}"
    );
}

#[test]
fn a_lock_file_reads_what_it_writes() {
    let checksum: Checksum = format!("sha256:{}", "a".repeat(64)).parse().unwrap();
    let platform = "linux-x86_64".parse::<urepo_sys::Platform>().unwrap();
    let lock = LockFile {
        urepo: Some(LockedUrepo {
            version: "0.1.0".parse().unwrap(),
            checksums: vec![PlatformChecksum {
                platform,
                checksum: checksum.clone(),
            }],
        }),
        archives: vec![LockedArchive {
            tool: "node".parse().unwrap(),
            version: "24.18.0".parse().unwrap(),
            platform,
            url: "https://nodejs.org/dist/node.tar.xz".to_owned(),
            hash: checksum,
        }],
    };
    let text = lock.to_toml();
    assert!(
        text.contains("[tools.node.\"24.18.0\".linux-x86_64]"),
        "{text}"
    );
    assert!(!text.contains("[tools]\n"), "{text}");
    assert_eq!(LockFile::parse(&text).unwrap(), lock);
    let node = "node".parse().unwrap();
    assert!(
        lock.archive(&node, &"24.18.0".parse().unwrap(), platform)
            .is_some()
    );
}

#[test]
fn a_lock_file_of_another_version_is_refused() {
    let problems = LockFile::parse("v = 2\n").unwrap_err();
    assert!(
        problems[0].to_string().contains("lock files of version 1"),
        "{problems:?}"
    );
}

#[test]
fn a_lock_file_names_known_platforms_and_hashes() {
    let source = "v = 1\n[tools.node.\"24.18.0\".beos-ppc]\nurl = \"u\"\nhash = \"md5:abc\"\n";
    let problems = LockFile::parse(source).unwrap_err();
    assert_eq!(problems.len(), 2, "{problems:?}");
}

#[test]
fn an_output_stays_inside_the_project_folder() {
    let problems = project_problems(
        "[task.a]\nrun = \"make\"\noutputs = [\"build/**\", \"../x\", \"/tmp/y\"]\n",
    );
    assert_eq!(problems.len(), 2, "{problems:?}");
}

#[test]
fn an_extension_detects_a_file_name_without_a_folder() {
    let source =
        "[extension]\nname = \"cmake\"\nschema = 1\n[detect]\nfile = \"src/CMakeLists.txt\"\n";
    let problems = urepo_core::config::ExtensionFile::parse(source).unwrap_err();
    assert_eq!(problems[0].kind.key(), Some("detect.file"));
}

#[test]
fn a_project_depends_on_project_names() {
    let problems = project_problems("[project]\ndepends = [\"core\", \"bad name\"]\n");
    assert!(mentions(&problems, "`project.depends`"), "{problems:?}");
}

#[test]
fn a_release_runner_is_a_plain_label_and_defaults_to_ubuntu_latest() {
    let problems =
        project_problems("[release.prod]\napply = \"deploy\"\nrunner = \"linux 8cpu\"\n");
    assert!(mentions(&problems, "runner label"), "{problems:?}");
    let file = ProjectFile::parse("[release.prod]\napply = \"deploy\"\nrunner = \"linux-8cpu\"\n")
        .expect("a valid file");
    assert_eq!(file.releases[0].runner.as_deref(), Some("linux-8cpu"));
    let file = ProjectFile::parse("[release.prod]\napply = \"deploy\"\n").expect("a valid file");
    assert_eq!(file.releases[0].runner, None);
}

#[test]
fn ambient_is_a_list_of_variables_at_the_top_of_the_root_file_or_in_a_task() {
    let file = ProjectFile::parse(
        "[project]\nname = \"api\"\n\n[task.test]\nrun = \"t\"\nambient = [\"DOCKER_HOST\"]\n",
    )
    .expect("a valid file");
    let TaskEntry::Defined(task) = &file.tasks[&"test".parse().expect("a task name")] else {
        panic!("the file defines the task");
    };
    assert_eq!(task.ambient.as_ref().map(Vec::len), Some(1));
    let problems = project_problems("[task.test]\nrun = \"t\"\nambient = [\"not a name\"]\n");
    assert!(!problems.is_empty());
    let problems = project_problems("[project]\nname = \"api\"\nambient = [\"CI\"]\n");
    assert!(mentions(&problems, "ambient"), "{problems:?}");
    let problems = root_problems("");
    assert!(problems.is_empty(), "{problems:?}");
    let root = RootFile::parse(&format!("ambient = [\"CI\"]\n{WORKSPACE}")).expect("valid");
    assert_eq!(root.ambient.len(), 1);
}

#[test]
fn a_project_file_with_a_top_level_ambient_says_to_move_it_to_its_tasks() {
    let source = "ambient = [\"CI\"]\n\n[project]\nname = \"api\"\n";
    let problems = ProjectFile::parse(source).expect_err("the file is refused");
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].line, Some(1));
    assert_eq!(
        problems[0].to_string(),
        "`ambient`: a project file names ambient variables only in its tasks: move these names to the `ambient` of each task that needs them"
    );
}

#[test]
fn a_tool_file_is_checked_like_every_file_with_its_lines() {
    let tool = "url = \"https://example.com/{version}/t-{target}.{format}\"\n\n\
                [platform.linux-x86_64]\ntarget = \"x86_64-unknown-linux-gnu\"\n\
                format = \"tar.xz\"\nbins = [\"t\"]\n\n[platform.amiga]\ntarget = \"a\"\n\
                format = \"zip\"\nbin = [\"t\"]\n";
    in_world(
        &[
            ("/w/.urepo/urepo.toml", WORKSPACE),
            ("/w/.urepo/tools/example-tool.toml", tool),
            (
                "/w/.urepo/tools/fine.toml",
                "url = \"u\"\n[platform.linux-x86_64]\ntarget = \"t\"\nformat = \"zip\"\nbin = [\".\"]\n",
            ),
            ("/w/.urepo/tools/rust.toml", "url = \"u\"\n"),
            ("/w/.urepo/tools/notes.md", "draft"),
        ],
        async |sys| {
            let (files, configuration) =
                Configuration::check_and_load(sys, Path::new("/w"), &builtins())
                    .expect("the workspace reads");
            let messages: Vec<String> = files
                .iter()
                .flat_map(|file| {
                    file.problems.iter().map(move |problem| {
                        format!(
                            "{}:{}: {}",
                            file.path.display(),
                            problem.line.unwrap_or_default(),
                            problem.message
                        )
                    })
                })
                .collect();
            let joined = messages.join("\n");
            assert!(
                joined.contains(".urepo/tools/example-tool.toml:5:"),
                "{joined}"
            );
            assert!(joined.contains("tar.xz"), "{joined}");
            assert!(
                joined.contains(".urepo/tools/example-tool.toml:6:"),
                "{joined}"
            );
            assert!(joined.contains("amiga"), "{joined}");
            assert!(
                joined.contains(".urepo/tools/rust.toml:0: only a tool file"),
                "{joined}"
            );
            assert!(
                joined.contains(".urepo/tools/notes.md:0: only a tool file"),
                "{joined}"
            );
            assert!(!joined.contains("fine.toml"), "{joined}");
            assert!(
                files
                    .iter()
                    .any(|file| file.path == Path::new(".urepo/tools/fine.toml"))
            );
            let configuration = configuration.expect("the root file reads");
            let names: Vec<&str> = configuration
                .tools
                .iter()
                .map(|tool| tool.name.as_str())
                .collect();
            assert_eq!(names, ["fine"]);
        },
    );
}

#[test]
fn a_stack_names_one_compose_file_or_a_list_and_may_build() {
    let one = ProjectFile::parse("[stack]\ncompose = \"compose.yaml\"\n").expect("valid");
    let stack = one.stack.expect("a stack").to_stack();
    assert_eq!(stack.compose, [PathBuf::from("compose.yaml")]);
    assert!(!stack.build);
    let many = ProjectFile::parse(
        "[stack]\ncompose = [\"../compose.yaml\", \"compose.dev.yaml\"]\nbuild = true\n",
    )
    .expect("valid");
    let stack = many.stack.expect("a stack").to_stack();
    assert_eq!(
        stack.compose,
        [
            PathBuf::from("../compose.yaml"),
            PathBuf::from("compose.dev.yaml")
        ]
    );
    assert!(stack.build);
    let default = ProjectFile::parse("[stack]\n").expect("valid");
    assert_eq!(
        default.stack.expect("a stack").to_stack().compose,
        [PathBuf::from("compose.yaml")]
    );
    assert!(mentions(
        &project_problems("[stack]\ncompose = []\n"),
        "at least one"
    ));
    assert!(!project_problems("[stack]\ncompose = 3\n").is_empty());
    assert!(!project_problems("[stack]\nbuild = \"yes\"\n").is_empty());
}

#[test]
fn after_false_is_for_a_projects_release_table_only() {
    let file =
        ProjectFile::parse("[release.qa]\napply = \"deploy\"\nafter = false\n").expect("valid");
    let table = &file.releases[0];
    assert!(table.gates.after.is_some());
    assert!(mentions(
        &project_problems("[release.qa]\napply = \"deploy\"\nafter = true\n"),
        "`false`"
    ));
    let problems = root_problems("\n[environment.dev]\nsource = \"main\"\nafter = false\n");
    assert!(
        mentions(&problems, "only a project's release table"),
        "{problems:?}"
    );
}
