//! `urepo config show` and `urepo config check`.

use std::path::Path;

use crate::support::workspace::{Workspace, cargo_workspace};

/// The tools of Listing 2.
const LISTING_2_TOOLS: &[(&str, &str)] =
    &[("node", "24.18.0"), ("python", "3.11.14"), ("uv", "0.10.9")];

#[test]
fn config_show_json_prints_one_document_with_its_version() {
    let workspace = Workspace::listing_2();
    let run = workspace.urepo(&["config", "show", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["v"], 1);
    assert_eq!(document["workspace"]["name"], "cloud");
}

#[test]
fn config_show_prints_the_workspace_as_text() {
    let workspace = Workspace::listing_2();
    let run = workspace.urepo(&["config", "show"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("workspace  cloud"), "{}", run.stdout);
    assert!(run.stdout.contains("node"), "{}", run.stdout);
    assert!(run.stdout.contains("prod"), "{}", run.stdout);
}

#[test]
fn quiet_silences_a_success() {
    let workspace = Workspace::listing_2();
    workspace.pin(LISTING_2_TOOLS);
    let run = workspace.urepo(&["config", "check", "--quiet"]);
    assert_eq!((run.status, run.stdout.as_str()), (0, ""));
}

#[test]
fn config_check_accepts_listing_2() {
    let workspace = Workspace::listing_2();
    workspace.pin(LISTING_2_TOOLS);
    let run = workspace.urepo(&["config", "check"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains(".urepo/urepo.toml"), "{}", run.stdout);
}

#[test]
fn config_check_names_the_file_the_line_and_the_nearest_key() {
    let workspace =
        Workspace::with_root("[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\nextnsions = []\n");
    let run = workspace.urepo(&["config", "check"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(
        run.stdout
            .contains(".urepo/urepo.toml:4: unknown key `workspace.extnsions`"),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout.contains("nearest known key is `extensions`"),
        "{}",
        run.stdout
    );
}

#[test]
fn config_show_of_a_wrong_file_fails_with_status_2_on_standard_error() {
    let workspace =
        Workspace::with_root("[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\nextnsions = []\n");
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
    let workspace = Workspace::listing_2();
    let elsewhere = Workspace::new();
    let there = workspace.path().to_str().expect("a path of text");
    let run = elsewhere.urepo(&["-C", there, "config", "show", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("\"cloud\""), "{}", run.stdout);
}

#[test]
fn a_folder_below_the_root_finds_the_workspace_above_it() {
    let workspace = Workspace::listing_2();
    workspace.pin(LISTING_2_TOOLS);
    workspace.write("apps/service/keep", "");
    let run = workspace.urepo_in(Path::new("apps/service"), &["config", "check"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
}

#[test]
fn a_relative_dash_c_starts_from_the_current_folder() {
    let workspace = Workspace::listing_2();
    workspace.pin(LISTING_2_TOOLS);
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
    assert!(root.contains("urepo      = \""), "{root}");
    assert!(workspace.path().join("urepo").exists());
    assert!(!workspace.path().join(".urepo/releases").exists());
    workspace.pin(&[]);
    let check = workspace.urepo(&["config", "check"]);
    assert_eq!(check.status, 0, "{}{}", check.stdout, check.stderr);
}

#[test]
fn config_check_after_init_says_how_to_pin_urepo_for_the_script() {
    let workspace = Workspace::new();
    assert_eq!(workspace.urepo(&["config", "init"]).status, 0);
    let check = workspace.urepo(&["config", "check"]);
    assert_eq!(check.status, 2, "{}{}", check.stdout, check.stderr);
    assert!(
        check
            .stdout
            .contains("the `urepo` script reads the pin; run `urepo tool install`"),
        "{}",
        check.stdout
    );
}

#[cfg(unix)]
#[test]
fn config_init_writes_the_urepo_script_as_an_executable() {
    use std::os::unix::fs::PermissionsExt as _;

    let workspace = Workspace::new();
    assert_eq!(workspace.urepo(&["config", "init"]).status, 0);
    let mode = std::fs::metadata(workspace.path().join("urepo"))
        .expect("the script")
        .permissions()
        .mode();
    assert_eq!(mode & 0o111, 0o111);
}

#[test]
fn config_init_writes_the_two_workflows() {
    let workspace = Workspace::new();
    assert_eq!(workspace.urepo(&["config", "init"]).status, 0);
    for (file, command) in [
        ("check.yml", "./urepo ci jobs"),
        ("release.yml", "./urepo ci apply --list"),
    ] {
        let text = std::fs::read_to_string(workspace.path().join(".github/workflows").join(file))
            .expect("the workflow");
        assert!(text.contains(command), "{file}");
    }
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
    let workspace = Workspace::listing_2();
    assert_eq!(workspace.urepo(&["config", "init"]).status, 2);
}

#[test]
fn config_init_enables_the_extension_that_finds_projects() {
    let Some(workspace) = cargo_workspace() else {
        return;
    };
    let run = workspace.urepo(&["config", "init", "--json"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    let root =
        std::fs::read_to_string(workspace.path().join(".urepo/urepo.toml")).expect("a root file");
    assert!(root.contains("extensions = [\"cargo\"]"), "{root}");
    workspace.pin(&[]);
    let check = workspace.urepo(&["config", "check"]);
    assert_eq!(check.status, 0, "{}{}", check.stdout, check.stderr);
}

/// A workspace with a root project, one project and a `mise.toml` that has a
/// translatable task, a tool of the catalog, a variable, and a tool the
/// catalog lacks.
fn mise_workspace() -> Workspace {
    let version = env!("CARGO_PKG_VERSION");
    let workspace = Workspace::with_root(&format!(
        "[workspace]\nname = \"site\"\nurepo = \"{version}\"\nextensions = []\n\n[project]\n"
    ));
    workspace.write(
        "mise.toml",
        "[tools]\nnode = \"22.4.0\"\nnot-a-real-tool = \"1\"\n\n[env]\nGREETING = \"hello\"\n\n[tasks.build]\nrun = \"echo build\"\ndescription = \"Build the site\"\n",
    );
    workspace
}

#[test]
fn config_import_mise_dry_run_writes_nothing() {
    let workspace = mise_workspace();
    let before = std::fs::read_to_string(workspace.path().join(".urepo/urepo.toml")).unwrap();
    let run = workspace.urepo(&["config", "import", "mise", "--dry-run"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("would be edited"), "{}", run.stdout);
    let after = std::fs::read_to_string(workspace.path().join(".urepo/urepo.toml")).unwrap();
    assert_eq!(before, after);
}

#[test]
fn config_import_mise_writes_tasks_that_config_check_accepts() {
    let workspace = mise_workspace();
    let run = workspace.urepo(&["config", "import", "mise"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    let written = std::fs::read_to_string(workspace.path().join(".urepo/urepo.toml")).unwrap();
    assert!(written.contains("echo build"), "{written}");
    workspace.pin(&[("node", "22.4.0")]);
    let check = workspace.urepo(&["config", "check"]);
    assert_eq!(check.status, 0, "{}{}", check.stdout, check.stderr);
}

#[test]
fn config_import_mise_leaves_mise_toml_as_it_was() {
    let workspace = mise_workspace();
    let path = workspace.path().join("mise.toml");
    let before = std::fs::read_to_string(&path).unwrap();
    assert_eq!(workspace.urepo(&["config", "import", "mise"]).status, 0);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
}

#[test]
fn config_import_mise_with_entries_left_to_port_still_succeeds_and_lists_them() {
    let workspace = mise_workspace();
    let run = workspace.urepo(&["config", "import", "mise"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    let (summary, rest) = run.stdout.split_once("\n\n").expect("a summary first");
    assert!(summary.contains("translated"), "{summary}");
    assert!(summary.contains("not-a-real-tool"), "{summary}");
    assert!(rest.contains("tool not-a-real-tool"), "{rest}");
}

#[test]
fn config_import_mise_without_a_mise_toml_exits_2() {
    let workspace = Workspace::with_root(
        "[workspace]\nname = \"site\"\nurepo = \"0.1.0\"\nextensions = []\n\n[project]\n",
    );
    let run = workspace.urepo(&["config", "import", "mise"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.contains("mise.toml"), "{}", run.stderr);
}

#[test]
fn config_show_writes_the_folder_of_the_root_project_as_a_dot() {
    let workspace = mise_workspace();
    let run = workspace.urepo(&["config", "show"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let row = run
        .stdout
        .lines()
        .find(|line| line.starts_with("site"))
        .expect("the root project's row");
    assert_eq!(row.split_whitespace().nth(1), Some("."), "{row}");
}

#[test]
fn without_a_token_config_check_prints_what_it_could_not_check_and_strict_fails_on_it() {
    let workspace = Workspace::listing_2();
    workspace.pin(LISTING_2_TOOLS);
    let run = workspace.urepo(&["config", "check"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("protected-main"), "{}", run.stdout);
    assert!(run.stdout.contains("not checked"), "{}", run.stdout);
    let strict = workspace.urepo(&["config", "check", "--strict"]);
    assert_eq!(strict.status, 2, "{}{}", strict.stdout, strict.stderr);
}

#[test]
fn config_check_json_carries_the_checks_by_name_with_their_status() {
    let workspace = Workspace::listing_2();
    workspace.pin(LISTING_2_TOOLS);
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
    assert!(statuses.contains(&("protected_main".to_owned(), "not_checked".to_owned())));
    assert!(statuses.contains(&("lock".to_owned(), "passed".to_owned())));
}

#[test]
fn config_show_prints_release_tables_and_contracts() {
    let workspace = Workspace::with_root(
        "[workspace]\nname = \"shop\"\nurepo = \"0.1.0\"\nextensions = []\n\n[environment.prod]\nsource = \"main\"\napprovals = 1\napprovers = [\"ann\"]\n\n[contract.api]\npaths = [\"api/schema.json\"]\nbinds = [\"hub\", \"portal\"]\ncheck = \"hub:compat\"\n",
    );
    workspace.write(
        "hub/urepo.toml",
        "[project]\nname = \"hub\"\n\n[task.compat]\nrun = \"compat\"\npass = [\"UREPO_PEER_COMMIT\"]\n\n[release.prod]\napply = \"deploy hub {instance}\"\ninstances = [\"eu\", \"us\"]\napprovals = 2\n",
    );
    workspace.write(
        "portal/urepo.toml",
        "[project]\nname = \"portal\"\n\n[release.prod]\napply = \"deploy portal\"\n",
    );
    let run = workspace.urepo(&["config", "show"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let line = |start: &str| {
        run.stdout
            .lines()
            .find(|line| line.starts_with(start))
            .unwrap_or_else(|| panic!("a line for {start} in {}", run.stdout))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(
        line("hub@prod"),
        "hub@prod deploy hub {instance} 2 approvals 2"
    );
    assert_eq!(line("portal@prod"), "portal@prod deploy portal 1 none");
    assert_eq!(line("api "), "api api/schema.json hub, portal hub:compat");
}
