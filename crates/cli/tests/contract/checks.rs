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
    expect(&repo, "init-nothing-behind", 0);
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

/// The workflows that `urepo init` writes for `examples/acme` and for the
/// fixture `large` are their golden files. `UREPO_WRITE_GOLDEN=1` writes
/// them again from what `urepo init` prints now.
#[test]
fn the_workflows_of_acme_and_of_large_are_their_golden_files() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/workflows");
    let write = std::env::var("UREPO_WRITE_GOLDEN").is_ok_and(|value| value == "1");
    for (repo, name) in [(Repo::acme(), "acme"), (Repo::fixture("large"), "large")] {
        let run = repo.urepo(&["init"]);
        assert_eq!(run.status, 0, "{}", run.err);
        for file in ["check", "deploy"] {
            let text = repo.read(&format!(".github/workflows/{file}.yml"));
            let golden = folder.join(format!("{name}-{file}.yml"));
            if write {
                std::fs::create_dir_all(&folder).expect("a folder is made");
                std::fs::write(&golden, &text).expect("a golden file is written");
            }
            let wanted = std::fs::read_to_string(&golden).expect("the golden file is there");
            assert!(
                text == wanted,
                "{name}-{file}.yml differs from what urepo init writes"
            );
        }
    }
}
