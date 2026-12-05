//! The golden files of `urepo init`. They belong to track C.

use super::*;

#[test]
fn init_new_repository() {
    let repo = Repo::acme_without_file();
    expect(&repo, "init-new-repository", 0);
    assert_eq!(
        repo.read("urepo.toml"),
        format!(
            "name  = \"acme\"\nurepo = \"{}\"\n\n[check]\ntasks = [\"build\", \"test\", \"lint\"]\n",
            env!("CARGO_PKG_VERSION")
        )
    );
    assert!(repo.root().join(".github/workflows/check.yml").is_file());
    let again = repo.urepo(&["init"]);
    assert_eq!(
        (again.status, again.both()),
        (0, String::new()),
        "nothing is behind"
    );
}

#[test]
fn init_update() {
    let mut repo = Repo::acme();
    assert_eq!(repo.urepo(&["init"]).status, 0);
    repo.commit("5b0e1a9");
    repo.replace(
        "urepo.toml",
        "environments = [\"dev\", \"qa\", \"prod\"]",
        "environments = [\"dev\", \"qa\", \"staging\", \"prod\"]",
    );
    expect(&repo, "init-update", 0);
}

/// The second `urepo init` of the tutorial, after the person adds the
/// environments, the tools, and the deploys to the file that it wrote.
#[test]
fn init_writes_the_deploy_workflow() {
    let repo = Repo::acme_without_file();
    assert_eq!(repo.urepo(&["init"]).status, 0);
    repo.write_the_file_of_acme();
    expect(&repo, "init-writes-the-deploy-workflow", 0);
    assert!(repo.root().join(".github/workflows/deploy.yml").is_file());
}

#[test]
fn init_json() {
    expect_json(&Repo::acme_without_file(), "init-json");
}
