//! The golden files of a project that deploys with `urepo-deploy-pulumi`.
//! They belong to step D3, part E6.

use std::fs;

use super::*;

/// `acme` with `infra`, a Pulumi program that every environment runs at
/// `8d2c7f0`, which has a state in each environment, and a change to it in
/// `3e1f0c2`, whose check passed.
fn infra_changed() -> Repo {
    let mut repo = Repo::acme();
    repo.write(
        "infra/package.json",
        r#"{"name": "infra", "private": true}"#,
    );
    repo.write("infra/Pulumi.yaml", "name: infra\nruntime: nodejs\n");
    repo.write("infra/index.ts", "export const www = \"acme.example\";\n");
    repo.append("urepo.toml", "\n[project.infra]\ndeploy = \"pulumi\"\n");
    let sha = repo.commit("infra");
    repo.relabel(&sha, "8d2c7f0");
    repo.github.mark(&sha, &["a", "b", "c", "d", "infra"]);
    for project in ["a", "b", "c", "infra"] {
        for environment in ENVIRONMENTS {
            repo.github.deployed(project, environment, &sha);
        }
    }
    fs::write(repo.outside().join("pulumi-infra"), "dev\nqa\nprod\n")
        .expect("the states of the stand-in are written");
    repo.append(
        "infra/index.ts",
        "export const api = \"api.acme.example\";\n",
    );
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &["a", "b", "c", "d", "infra"]);
    repo
}

#[test]
#[ignore = "integration: needs D1 to read a build that keeps no files, and D2"]
fn deploy_pulumi() {
    let repo = infra_changed();
    expect_with(&repo, "deploy-pulumi", 0, &support::DEPLOY_JOB);
    let message = "--message urepo deploys 3e1f0c2 --non-interactive (in infra)";
    assert_eq!(
        repo.calls_of("pulumi "),
        [
            "pulumi install --non-interactive (in infra)".to_owned(),
            "pulumi stack select dev --create --non-interactive (in infra)".to_owned(),
            format!("pulumi up -s dev --refresh --yes --skip-preview {message}"),
            "pulumi install --non-interactive (in infra)".to_owned(),
            "pulumi stack select qa --create --non-interactive (in infra)".to_owned(),
            format!("pulumi up -s qa --refresh --yes --skip-preview {message}"),
        ]
    );
}

#[test]
#[ignore = "integration: needs D1 to read a build that keeps no files, and D2"]
fn deploy_pulumi_dry_run() {
    let repo = infra_changed();
    let run = repo.deploy_job(&["deploy", "infra@dev"]);
    assert_eq!(run.status, 0, "{}", run.both());
    repo.forget_calls();
    expect(&repo, "deploy-pulumi-dry-run", 0);
    let calls = repo.calls_of("pulumi ");
    assert!(
        !calls
            .iter()
            .any(|call| call.starts_with("pulumi up") || call.contains("--create")),
        "a dry run changes nothing: {calls:?}"
    );
}
