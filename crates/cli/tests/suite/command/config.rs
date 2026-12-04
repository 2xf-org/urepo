//! `urepo config show`, `urepo config init`, `urepo config workflows` and
//! `urepo config check`.

use std::path::Path;

use crate::support::workspace::{Workspace, cargo_workspace};

/// The tools of the complete root file.
const CLOUD_ROOT_TOOLS: &[(&str, &str)] =
    &[("node", "24.18.0"), ("python", "3.11.14"), ("uv", "0.10.9")];

#[test]
fn config_show_json_prints_one_document_with_its_version() {
    let workspace = Workspace::cloud_root();
    let run = workspace.urepo(&["config", "show", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["v"], 1);
    assert_eq!(document["name"], "cloud");
}

#[test]
fn config_show_prints_the_workspace_as_text() {
    let workspace = Workspace::cloud_root();
    let run = workspace.urepo(&["config", "show"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("workspace  cloud"), "{}", run.stdout);
    assert!(run.stdout.contains("prod"), "{}", run.stdout);
    assert!(!run.stdout.contains("node"), "{}", run.stdout);
}

#[test]
fn config_check_accepts_the_cloud_root() {
    let workspace = Workspace::cloud_root();
    workspace.pin(CLOUD_ROOT_TOOLS);
    let run = workspace.urepo(&["config", "check"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains(".urepo/urepo.toml"), "{}", run.stdout);
}

#[test]
fn config_check_names_the_file_the_line_and_the_nearest_key() {
    let workspace =
        Workspace::with_root("[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\nskpi = []\n");
    let run = workspace.urepo(&["config", "check"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(
        run.stdout
            .contains(".urepo/urepo.toml:4: unknown key `workspace.skpi`"),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout.contains("nearest known key is `skip`"),
        "{}",
        run.stdout
    );
}

#[test]
fn config_show_of_a_wrong_file_fails_with_status_2_on_standard_error() {
    let workspace =
        Workspace::with_root("[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\nskpi = []\n");
    let run = workspace.urepo(&["config", "show"]);
    assert_eq!(run.status, 2);
    assert!(
        run.stderr.starts_with("error: .urepo/urepo.toml:4:"),
        "{}",
        run.stderr
    );
    assert_eq!(run.stdout, "");
}

#[test]
fn dash_c_names_the_folder_to_act_in() {
    let workspace = Workspace::cloud_root();
    let elsewhere = Workspace::new();
    let there = workspace.path().to_str().expect("a path of text");
    let run = elsewhere.urepo(&["-C", there, "config", "show", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("\"cloud\""), "{}", run.stdout);
}

#[test]
fn a_folder_below_the_root_finds_the_workspace_above_it() {
    let workspace = Workspace::cloud_root();
    workspace.pin(CLOUD_ROOT_TOOLS);
    workspace.write("apps/service/keep", "");
    let run = workspace.urepo_in(Path::new("apps/service"), &["config", "check"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
}

#[test]
fn a_relative_dash_c_starts_from_the_current_folder() {
    let workspace = Workspace::cloud_root();
    workspace.pin(CLOUD_ROOT_TOOLS);
    workspace.write("apps/keep", "");
    let run = workspace.urepo_in(Path::new("apps"), &["-C", "..", "config", "check"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
}

#[test]
fn config_init_in_an_empty_folder_makes_a_workspace_that_checks() {
    let workspace = Workspace::new();
    let run = workspace.urepo(&["config", "init"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let root =
        std::fs::read_to_string(workspace.path().join(".urepo/urepo.toml")).expect("a root file");
    assert!(root.contains("urepo = \""), "{root}");
    assert!(!workspace.path().join(".urepo/releases").exists());
    workspace.pin(&[]);
    let check = workspace.urepo(&["config", "check"]);
    assert_eq!(check.status, 0, "{}{}", check.stdout, check.stderr);
}

#[test]
fn config_init_writes_the_check_workflow_and_no_release_workflow_without_an_environment() {
    let workspace = Workspace::new();
    assert_eq!(workspace.urepo(&["config", "init"]).status, 0);
    let workflows = workspace.path().join(".github/workflows");
    let text = std::fs::read_to_string(workflows.join("check.yml")).expect("the workflow");
    assert!(text.starts_with("# urepo generates this file"), "{text}");
    assert!(text.contains("run: urepo ci jobs"), "{text}");
    assert!(
        text.contains("releases/download/v$version/install.sh\" | UREPO_VERSION=\"$version\" sh"),
        "{text}"
    );
    assert!(!workflows.join("release.yml").exists());
    assert!(!workspace.path().join("urepo").exists());
}

/// The store credentials go into the root file, so that `urepo config
/// workflows` writes the same workflow again.
#[test]
fn config_init_with_store_keys_records_them_so_a_rewrite_changes_nothing() {
    let workspace = Workspace::new();
    assert_eq!(
        workspace.urepo(&["config", "init", "--store-keys"]).status,
        0
    );
    let root =
        std::fs::read_to_string(workspace.path().join(".urepo/urepo.toml")).expect("a root file");
    assert!(root.contains("[store]\ncredentials = \"keys\"\n"), "{root}");
    let run = workspace.urepo(&["config", "workflows", "--json"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    let document = run.document();
    assert_eq!(
        document["entries"][0]["path"],
        ".github/workflows/check.yml"
    );
    assert_eq!(document["entries"][0]["action"], "unchanged");
    assert_eq!(document["entries"].as_array().map(Vec::len), Some(1));
}

/// A workspace with two environments, one of them under another name in
/// GitHub, a named required check, and two projects that release.
fn releasing_workspace() -> Workspace {
    let workspace = Workspace::with_root(
        "[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\n\n[github]\ncheck = \"CI Ready\"\n\n\
         [environment.dev]\nsource = \"main\"\nauto = true\n\n\
         [environment.prod]\nafter = \"dev\"\ngithub = \"aws-prod\"\n",
    );
    for project in ["web", "hub/api"] {
        workspace.write(
            &format!("{project}/urepo.toml"),
            &format!(
                "[project]\nname = \"{project}\"\n\n[release.dev]\napply = \"true\"\n\n\
                 [release.prod]\napply = \"true\"\n"
            ),
        );
    }
    workspace.write(
        "docs/urepo.toml",
        "[project]\nname = \"docs\"\n\n[task.build]\nrun = \"true\"\n",
    );
    workspace
}

#[test]
fn config_workflows_writes_both_workflows_from_the_configuration() {
    let workspace = releasing_workspace();
    workspace.write(
        ".urepo/github/steps.yml",
        "- name: Start the compile cache\n  run: |\n    sccache --start-server\n",
    );
    workspace.write(".urepo/github/env.yml", "CARGO_INCREMENTAL: \"0\"\n");
    workspace.write(
        ".urepo/github/release-env.yml",
        "RAILWAY_TOKEN: ${{ secrets.RAILWAY_TOKEN }}\n",
    );
    let dry = workspace.urepo(&["config", "workflows", "--dry-run"]);
    assert_eq!(dry.status, 0, "{}", dry.stderr);
    assert!(dry.stdout.contains("would create"), "{}", dry.stdout);
    assert!(!workspace.path().join(".github").exists());

    let run = workspace.urepo(&["config", "workflows"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let read = |file: &str| {
        std::fs::read_to_string(workspace.path().join(".github/workflows").join(file))
            .expect("the workflow")
    };
    let (check, release) = (read("check.yml"), read("release.yml"));
    assert!(
        check.contains("  result:\n    name: \"CI Ready\"\n"),
        "{check}"
    );
    assert!(
        release.contains("          - \"all\"\n          - \"hub/api\"\n          - \"web\"\n"),
        "{release}"
    );
    assert!(
        release.contains("          - \"dev\"\n          - \"prod\"\n"),
        "{release}"
    );
    assert!(!release.contains("\"docs\""), "{release}");
    assert!(
        release.contains(
            "          RAILWAY_TOKEN: ${{ secrets.RAILWAY_TOKEN }}\n        run: exec urepo ci apply \"$RELEASE\"\n"
        ),
        "the release job's variables sit on the step that applies: {release}"
    );
    assert!(
        check.contains("run: exec urepo ci run \"$RUNNER\" \"$GROUP\""),
        "{check}"
    );
    assert!(
        release.contains("fromJSON('{\"prod\":\"aws-prod\"}')[matrix.release.env]"),
        "{release}"
    );
    for text in [&check, &release] {
        assert!(
            text.contains("env:\n  CARGO_INCREMENTAL: \"0\"\n"),
            "{text}"
        );
        assert_eq!(
            text.matches("      - name: Start the compile cache\n        run: |\n          sccache --start-server\n")
                .count(),
            1,
            "{text}"
        );
    }
    let again = workspace.urepo(&["config", "workflows"]);
    assert!(!again.stdout.contains("updated"), "{}", again.stdout);
    assert_eq!(
        again.stdout.matches("unchanged").count(),
        2,
        "{}",
        again.stdout
    );
}

/// A workflow that differs from what the configuration gives is a problem
/// that names the command; a workflow the repository does not have is none.
#[test]
fn config_check_fails_when_a_workflow_drifts_and_names_the_command() {
    let workspace = releasing_workspace();
    workspace.pin(&[]);
    let missing = workspace.urepo(&["config", "check"]);
    assert_eq!(missing.status, 0, "{}{}", missing.stdout, missing.stderr);
    assert_eq!(workspace.urepo(&["config", "workflows"]).status, 0);
    let current = workspace.urepo(&["config", "check"]);
    assert_eq!(current.status, 0, "{}{}", current.stdout, current.stderr);

    workspace.write(
        "worker/urepo.toml",
        "[project]\nname = \"worker\"\n\n[release.dev]\napply = \"true\"\n",
    );
    let drifted = workspace.urepo(&["config", "check"]);
    assert_eq!(drifted.status, 2, "{}{}", drifted.stdout, drifted.stderr);
    assert!(
        drifted.stdout.contains(
            "generated: `.github/workflows/release.yml` differs from what the configuration \
             gives; run `urepo config workflows`"
        ),
        "{}",
        drifted.stdout
    );
    assert!(!drifted.stdout.contains("check.yml"), "{}", drifted.stdout);
    let rewritten = workspace.urepo(&["config", "workflows"]);
    assert!(
        rewritten.stdout.contains("release.yml  updated"),
        "{}",
        rewritten.stdout
    );
    assert_eq!(workspace.urepo(&["config", "check"]).status, 0);
}

#[test]
fn steps_that_are_not_a_list_of_steps_stop_the_workflows_with_status_2() {
    let workspace = releasing_workspace();
    workspace.pin(&[]);
    workspace.write(".urepo/github/steps.yml", "name: not a list\n");
    let run = workspace.urepo(&["config", "workflows"]);
    assert_eq!(run.status, 2, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stderr
            .contains("`.urepo/github/steps.yml` is not one YAML list of steps"),
        "{}",
        run.stderr
    );
    let check = workspace.urepo(&["config", "check"]);
    assert_eq!(check.status, 2, "{}", check.stdout);
    assert!(check.stdout.contains("steps.yml"), "{}", check.stdout);
}

#[test]
fn config_init_dry_run_writes_nothing_and_says_what_it_would() {
    let workspace = Workspace::new();
    let run = workspace.urepo(&["config", "init", "--dry-run"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("would create"), "{}", run.stdout);
    assert_eq!(
        std::fs::read_dir(workspace.path())
            .expect("a folder")
            .count(),
        0
    );
}

#[test]
fn config_init_names_the_workspace_as_asked() {
    let workspace = Workspace::new();
    let run = workspace.urepo(&["config", "init", "--name", "cloud", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["name"], "cloud");
}

#[test]
fn config_init_in_a_workspace_exits_2() {
    let workspace = Workspace::cloud_root();
    assert_eq!(workspace.urepo(&["config", "init"]).status, 2);
}

#[test]
fn config_init_in_a_cargo_workspace_makes_a_workspace_that_checks() {
    let Some(workspace) = cargo_workspace() else {
        return;
    };
    let run = workspace.urepo(&["config", "init", "--json"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    workspace.pin(&[]);
    let check = workspace.urepo(&["config", "check"]);
    assert_eq!(check.status, 0, "{}{}", check.stdout, check.stderr);
}

#[test]
fn config_check_json_carries_the_checks_by_name_with_their_status() {
    let workspace = Workspace::cloud_root();
    workspace.pin(CLOUD_ROOT_TOOLS);
    let run = workspace.urepo(&["config", "check", "--json"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["v"], 1);
    let statuses: Vec<(String, String)> = document["checks"]
        .as_array()
        .expect("checks")
        .iter()
        .map(|check| {
            (
                check["name"].as_str().expect("a name").to_owned(),
                check["status"].as_str().expect("a status").to_owned(),
            )
        })
        .collect();
    assert!(statuses.contains(&("lock".to_owned(), "passed".to_owned())));
}

#[test]
fn a_project_named_all_that_releases_is_a_problem_of_the_generated_check() {
    let workspace = releasing_workspace();
    workspace.pin(&[]);
    workspace.write(
        "all/urepo.toml",
        "[project]\nname = \"all\"\n\n[release.dev]\napply = \"true\"\n",
    );
    let check = workspace.urepo(&["config", "check"]);
    assert_eq!(check.status, 2, "{}", check.stdout);
    assert!(
        check
            .stdout
            .contains("generated: a project with a release table has the name `all`"),
        "{}",
        check.stdout
    );
}
