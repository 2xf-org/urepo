//! The golden files of `urepo init`. They belong to track C.

use super::*;

#[test]
#[ignore = "C1: urepo init is not built yet"]
fn init_new_repository() {
    let repo = Repo::acme_without_file();
    expect(&repo, "init-new-repository", 0);
    assert!(repo.root().join("urepo.toml").is_file());
    assert!(repo.root().join(".github/workflows/check.yml").is_file());
}

#[test]
#[ignore = "C1: urepo init is not built yet"]
fn init_update() {
    let mut repo = Repo::acme();
    assert_eq!(repo.urepo(&["init"]).status, 0);
    repo.commit("init");
    repo.replace(
        "urepo.toml",
        "environments = [\"dev\", \"qa\", \"prod\"]",
        "environments = [\"dev\", \"qa\", \"staging\", \"prod\"]",
    );
    expect(&repo, "init-update", 0);
}

#[test]
#[ignore = "C1: urepo init is not built yet"]
fn init_writes_the_deploy_workflow() {
    let repo = Repo::acme();
    expect(&repo, "init-writes-the-deploy-workflow", 0);
    assert!(repo.root().join(".github/workflows/deploy.yml").is_file());
}

#[test]
#[ignore = "C1: urepo init is not built yet"]
fn init_json() {
    expect_json(&Repo::acme_without_file(), "init-json");
}
