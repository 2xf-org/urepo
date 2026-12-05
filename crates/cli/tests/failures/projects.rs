//! The failure cases of what changed when projects, manifests, and lockfiles change, and the fixtures. They belong to track P.

use super::*;

/// A lockfile has a form that the extension does not know: urepo counts the
/// whole lockfile as an input of each project that it covers.
#[test]
fn a_lockfile_of_an_unknown_form_reruns_every_project_of_it() {
    let mut repo = Repo::fixture("sites");
    passes(&repo.urepo(&["run", "test"]));
    let lock = repo.read("package-lock.json");
    repo.write(
        "package-lock.json",
        &lock.replace("\"lockfileVersion\": 3", "\"lockfileVersion\": 1"),
    );
    repo.commit("old lock");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    for project in [
        "north.org",
        "south.org",
        "east.dev",
        "west.fund",
        "central.design",
        "ui",
        "content",
    ] {
        assert_eq!(
            state(&run.out, &format!("{project}:test")),
            "ran",
            "{project}"
        );
    }
    for crate_name in ["axle-core", "axle-io", "axle-cli", "axle-check"] {
        assert_eq!(
            state(&run.out, &format!("{crate_name}:test")),
            "cached",
            "{crate_name}"
        );
    }
}

/// A change to the root lockfile reruns only the projects that use the
/// changed package.
#[test]
fn a_change_to_the_root_lockfile_reruns_only_the_projects_that_use_the_package() {
    let mut repo = Repo::fixture("sites");
    passes(&repo.urepo(&["run", "test"]));
    let lock = repo.read("package-lock.json");
    repo.write(
        "package-lock.json",
        &lock
            .replace("shortid-lite-1.0.9.tgz", "shortid-lite-1.0.10.tgz")
            .replacen("\"version\": \"1.0.9\"", "\"version\": \"1.0.10\"", 1),
    );
    repo.commit("bump");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    assert_eq!(state(&run.out, "west.fund:test"), "ran");
    for project in [
        "north.org",
        "south.org",
        "east.dev",
        "central.design",
        "ui",
        "content",
    ] {
        assert_eq!(
            state(&run.out, &format!("{project}:test")),
            "cached",
            "{project}"
        );
    }
}

/// A commit renames a project: urepo tests each project that needed it, and
/// keeps no record of the old name.
#[test]
fn a_renamed_project_reruns_what_needs_it_and_leaves_nothing_behind() {
    let mut repo = started();
    repo.git(&["mv", "d", "prices"]);
    for project in ["a", "b"] {
        repo.replace(
            &format!("{project}/pyproject.toml"),
            "path = \"../d\"",
            "path = \"../prices\"",
        );
    }
    repo.commit("rename");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    for task in ["prices:test", "a:test", "b:test"] {
        assert_eq!(state(&run.out, task), "ran", "{task}");
    }
    assert!(!run.out.contains("d:test"), "{}", run.out);
    let list = repo.urepo(&["list"]);
    assert!(
        !list.out.lines().any(|line| line.starts_with("d ")),
        "{}",
        list.out
    );
    let run = repo.urepo(&["run", "d:test"]);
    assert_eq!(run.status, 2, "{}", run.both());
}

/// A commit deletes a project: urepo tests each project that needed it.
#[test]
fn a_deleted_project_reruns_what_needs_it() {
    let mut repo = started();
    repo.remove("d");
    for project in ["a", "b"] {
        repo.write(
            &format!("{project}/pyproject.toml"),
            &format!("[project]\nname         = \"{project}\"\ndependencies = []\n"),
        );
    }
    repo.commit("delete");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    for task in ["a:test", "b:test"] {
        assert_eq!(state(&run.out, task), "ran", "{task}");
    }
    assert!(!run.out.contains("d:test"), "{}", run.out);
}

/// The members of the npm workspace at the root that are not deployed,
/// `content` and `ui`, fold into one row named for the repository.
#[test]
fn the_sites_fixture_has_four_crates_five_sites_and_two_packages() {
    let repo = Repo::fixture("sites");
    let mut names = listed(&repo, &["list"]);
    names.sort();
    assert_eq!(
        names,
        [
            "axle (4 crates)",
            "central.design",
            "east.dev",
            "north.org",
            "sites (2 packages)",
            "south.org",
            "west.fund",
        ]
    );
}

#[test]
fn the_large_fixture_names_two_folders_of_one_name_by_their_paths() {
    let repo = Repo::fixture("large");
    let engine = listed(&repo, &["list", "engine"]);
    assert_eq!(engine.len(), 20, "{engine:?}");
    assert!(engine.contains(&"crates/config".to_owned()), "{engine:?}");
    let web = listed(&repo, &["list", "web"]);
    assert!(web.contains(&"packages/config".to_owned()), "{web:?}");
}

/// The fixtures are what `generate.py` writes.
#[test]
fn the_fixtures_are_what_the_script_writes() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let copy = tempfile::tempdir().expect("a temporary folder opens");
    fs::copy(
        fixtures.join("generate.py"),
        copy.path().join("generate.py"),
    )
    .expect("the script copies");
    let python = Command::new("python3")
        .arg("-I")
        .arg(copy.path().join("generate.py"))
        .status();
    let Ok(status) = python else {
        return;
    };
    assert!(status.success());
    for fixture in ["sites", "large"] {
        let diff = Command::new("diff")
            .args(["-r", "-q"])
            .arg(fixtures.join(fixture).join("tree"))
            .arg(copy.path().join(fixture).join("tree"))
            .output()
            .expect("diff starts");
        assert!(
            diff.status.success(),
            "run python3 crates/cli/tests/fixtures/generate.py:\n{}",
            String::from_utf8_lossy(&diff.stdout)
        );
    }
}

/// Each name that `urepo list` prints can be typed back: the row of a
/// workspace stands for each of its projects.
#[test]
fn the_row_of_a_workspace_runs_each_of_its_projects() {
    let repo = Repo::fixture("large");
    let run = repo.urepo(&["run", "ml:lint", "--dry-run"]);
    passes(&run);
    for package in ["common", "datasets", "eval", "features", "train"] {
        assert!(
            run.out.contains(&format!("{package}:lint")),
            "{package}\n{}",
            run.out
        );
    }
    assert!(!run.out.contains("serve:lint"), "{}", run.out);
}
