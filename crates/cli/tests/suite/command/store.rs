//! `urepo store`, on a `HOME` that is the workspace's temporary folder, so the
//! tests never touch the store of the machine.

use crate::support::workspace::Workspace;

fn workspace() -> Workspace {
    Workspace::with_root(
        "[workspace]\nname = \"site\"\nurepo = \"0.1.0\"\nextensions = []\n\n[store]\nkeep = \"1GB\"\n",
    )
}

#[test]
fn status_of_an_empty_store_says_so() {
    let workspace = workspace();
    let run = workspace.urepo(&["store", "status"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("records   0"), "{}", run.stdout);
    assert!(run.stdout.contains("0B of 1GB kept"), "{}", run.stdout);
    assert!(run.stdout.contains("remote  none"), "{}", run.stdout);
}

#[test]
fn status_says_the_variable_turned_the_remote_off() {
    let workspace = Workspace::with_root(
        "[workspace]\nname = \"site\"\nurepo = \"0.1.0\"\nextensions = []\n\n[store]\nremote = \"s3://bucket\"\n",
    );
    let run = workspace.urepo_with(&["store", "status"], &[("UREPO_STORE_REMOTE", "off")]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(
        run.stdout
            .trim_end()
            .ends_with("remote  s3://bucket\nstatus  turned off by UREPO_STORE_REMOTE=off"),
        "{}",
        run.stdout
    );
    let run = workspace.urepo_with(&["store", "status"], &[("UREPO_STORE_REMOTE", "no")]);
    assert_eq!(run.status, 2, "{}", run.stdout);
    assert!(
        run.stderr
            .contains("UREPO_STORE_REMOTE is `no`, which is not valid: it is `off`, or unset"),
        "{}",
        run.stderr
    );
}

#[test]
fn status_json_has_the_local_store_and_no_remote() {
    let workspace = workspace();
    let run = workspace.urepo(&["store", "status", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document = run.document();
    assert_eq!(document["v"], 1);
    assert_eq!(document["local"]["records"], 0);
    assert_eq!(
        document["local"]["keep"], "1GB",
        "written as `config show` writes it"
    );
    assert_eq!(document["remote"], serde_json::Value::Null);
}

#[test]
fn status_reads_the_store_under_the_home_folder() {
    let workspace = workspace();
    let run = workspace.urepo(&["store", "status", "--json"]);
    let document = run.document();
    let folder = document["local"]["folder"].as_str().expect("a folder");
    assert!(
        std::path::Path::new(folder).starts_with(workspace.path()),
        "{folder}"
    );
}

#[test]
fn a_dry_run_of_clean_drops_nothing_and_says_what_it_would() {
    let workspace = workspace();
    let run = workspace.urepo(&["store", "clean", "--all", "--dry-run"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(
        run.stdout
            .trim_end()
            .ends_with("\nnothing would be dropped"),
        "{}",
        run.stdout
    );
}

#[test]
fn clean_of_an_empty_store_succeeds() {
    let workspace = workspace();
    let run = workspace.urepo(&["store", "clean"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(
        run.stdout.trim_end().ends_with("\nnothing to drop"),
        "{}",
        run.stdout
    );
}

#[test]
fn clean_json_is_the_view() {
    let workspace = workspace();
    let run = workspace.urepo(&["store", "clean", "--dry-run", "--json"]);
    let document = run.document();
    assert_eq!(document["v"], 1);
    assert_eq!(document["dry_run"], true);
    assert_eq!(document["scope"], "down_to_keep");
}

#[test]
fn a_store_command_outside_a_workspace_exits_2() {
    let workspace = Workspace::new();
    assert_eq!(workspace.urepo(&["store", "status"]).status, 2);
}
