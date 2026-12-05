//! The failure cases that need two tracks. They belong to the integrator.

use super::*;
use crate::support::stand_ins::tools::prepare_home;

/// A manifest cannot be read: urepo fails that project, skips each project
/// that needs it, and runs the others.
#[test]
fn a_manifest_that_cannot_be_read_fails_only_its_project() {
    let mut repo = Repo::fixture("large");
    repo.write(
        "ml/packages/datasets/pyproject.toml",
        "[project\nname = \"datasets\n",
    );
    repo.commit("broken");
    let run = repo.urepo(&["run", "test"]);
    assert_eq!(run.status, 1, "{}", run.both());
    assert_eq!(state(&run.out, "datasets:test"), "failed");
    for needs in ["features", "train", "eval", "serve"] {
        assert_eq!(
            state(&run.out, &format!("{needs}:test")),
            "skipped",
            "{needs}"
        );
    }
    for other in ["common:test", "types:test", "dashboard:test", "ui:test"] {
        assert_eq!(state(&run.out, other), "ran", "{other}");
    }
    assert!(
        !run.out.contains("cached"),
        "a task that urepo could not check is never cached"
    );
    let fix = "fix: correct ml/packages/datasets/pyproject.toml";
    assert!(run.both().contains(fix), "{}", run.both());
    let list = repo.urepo(&["list"]);
    passes(&list);
    assert!(listed(&repo, &["list"]).contains(&"datasets".to_owned()));
    assert!(
        list.err
            .contains("ml/packages/datasets/pyproject.toml cannot be read"),
        "{}",
        list.err
    );
    assert!(list.err.contains(fix), "{}", list.err);
    let one = repo.urepo(&["list", "datasets"]);
    passes(&one);
    assert!(one.out.contains("would fail"), "{}", one.out);
    assert!(one.err.contains(fix), "{}", one.err);
}

/// The build of an old commit is gone: urepo says so, and makes it again
/// from the files of that commit, on a new runner whose cache holds no
/// build and no result of a task. The checkout does not change.
#[test]
fn a_build_that_is_gone_is_made_again_from_its_commit() {
    let repo = c_in_dev();
    for environment in ["qa", "prod"] {
        passes(&repo.urepo(&["deploy", &format!("c@{environment}")]));
        let commit = repo
            .github
            .requested_commit()
            .expect("a request names its commit");
        passes(&repo.deploy_job(&["deploy", &format!("c@{environment}"), "--commit", &commit]));
    }
    let start = repo
        .git(&["rev-list", "--max-parents=0", "HEAD"])
        .trim()
        .to_owned();
    let builds = repo.calls_of("npm run build").len();
    let head = repo.git(&["rev-parse", "HEAD"]);
    let runner = repo.outside().join("runner");
    prepare_home(&repo, &runner);
    let runner = runner.display().to_string();
    let mut variables = DEPLOY_JOB.to_vec();
    variables.push(("HOME", &runner));
    let run = repo.run_in(
        &repo.root(),
        &["deploy", "c@prod", "--commit", &start],
        &variables,
    );
    passes(&run);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    assert!(repo.read("c/index.html").contains("<p>new</p>"));
    let trees = repo.outside().join("runner/.urepo/cache/trees");
    assert!(
        fs::read_dir(&trees).map_or(true, |mut entries| entries.next().is_none()),
        "the folder of the old commit is removed"
    );
    assert!(run.out.contains("is gone"), "{}", run.out);
    assert_eq!(
        repo.calls_of("npm run build").len(),
        builds + 1,
        "{:?}",
        repo.calls()
    );
    let sent = repo.calls_of("wrangler sends");
    assert_eq!(
        sent.last().map(String::as_str),
        Some("wrangler sends <h1>acme</h1> (in c)")
    );
}

/// The crates of one Cargo workspace run a task with one command: one
/// process for the crates that have work, and one row for each crate.
#[test]
fn the_crates_of_a_workspace_run_their_tests_with_one_command() {
    let repo = Repo::fixture("sites");
    let crates = ["axle-check", "axle-cli", "axle-core", "axle-io"];
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    let started = repo.calls_of("cargo test");
    assert_eq!(started.len(), 1, "{started:?}");
    for name in crates {
        assert!(
            started[0].contains(&format!("-p {name}")),
            "{name}: {started:?}"
        );
        assert_eq!(state(&run.out, &format!("{name}:test")), "ran", "{name}");
    }
}

/// A shallow clone has only a part of the history of `main`: `urepo deploy`
/// cannot count what is behind, so it refuses with the fix. A run compares
/// what files hold, so it needs no history. The deploy workflow fetches the
/// whole history.
#[test]
fn a_deploy_in_a_shallow_clone_is_refused_with_the_fix() {
    let repo = c_in_dev();
    let clone = shallow_clone(&repo, "main", "clone");
    let run = repo.run_in(&clone, &["deploy"], &[]);
    assert_eq!(run.status, 1, "{}", run.both());
    assert!(
        run.err.contains("fix: git fetch --unshallow"),
        "{}",
        run.both()
    );
    passes(&repo.run_in(&clone, &["run", "--dry-run"], &[]));
    passes(&repo.urepo(&["init"]));
    let workflow = repo.read(".github/workflows/deploy.yml");
    assert!(workflow.contains("fetch-depth: 0"), "{workflow}");
}
