//! The golden files of `urepo install` and the programs of a pinned tool. They belong to track L.

use super::*;

/// This test downloads the real tools.
#[test]
#[ignore = "L1: urepo install is not built yet"]
fn install() {
    let mut repo = Repo::acme();
    // A laptop that ran the tasks of a and b has python and uv.
    repo.replace("urepo.toml", "node   = \"24.18.0\"\n", "");
    install_in(&repo, &repo.outside().join("home"));
    // A second laptop pins node, and commits the lock.
    repo.replace("urepo.toml", "[tools]\n", "[tools]\nnode   = \"24.18.0\"\n");
    let other = repo.outside().join("other-home");
    std::fs::create_dir_all(&other).expect("a folder is made");
    install_in(&repo, &other);
    repo.commit("node");
    expect(&repo, "install", 0);
}

/// This test downloads the real tools.
#[test]
#[ignore = "L1: the lock is not built yet"]
fn install_new_pin() {
    let repo = Repo::acme();
    install_in(&repo, &repo.outside().join("home"));
    repo.replace("urepo.toml", "node   = \"24.18.0\"", "node   = \"24.19.0\"");
    expect(&repo, "install-new-pin", 0);
}

/// This test downloads the real tools.
#[test]
#[ignore = "L1: the lock is not built yet"]
fn install_lock_behind_in_ci() {
    let mut repo = Repo::acme();
    install_in(&repo, &repo.outside().join("home"));
    repo.commit("lock");
    repo.replace("urepo.toml", "node   = \"24.18.0\"", "node   = \"24.19.0\"");
    expect_with(&repo, "install-lock-behind-in-ci", 1, &support::CHECK_JOB);
    assert!(
        !repo.read("urepo.lock").contains("24.19.0"),
        "CI does not change the lock"
    );
}

#[test]
#[ignore = "L1: the lock is not built yet"]
fn tool_not_in_the_lock() {
    let repo = Repo::acme();
    repo.replace("urepo.toml", "node   = \"24.18.0\"", "node   = \"24.19.0\"");
    let expected = support::read_golden(GOLDEN, "tool-not-in-the-lock.txt").remove(0);
    let bin = repo.outside().join("home/.urepo/bin");
    let output = std::process::Command::new(bin.join(&expected.program))
        .args(&expected.arguments)
        .current_dir(repo.root())
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("HOME", repo.outside().join("home"))
        .output()
        .expect("the entry of node starts");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(printed, expected.output);
    assert!(
        !repo.root().join("urepo.lock").exists(),
        "a name never changes the lock"
    );
}

/// This test downloads the real tools.
#[test]
#[ignore = "L1: urepo install is not built yet"]
fn install_json() {
    let mut repo = Repo::acme();
    repo.replace("urepo.toml", "node   = \"24.18.0\"\n", "");
    install_in(&repo, &repo.outside().join("home"));
    repo.replace("urepo.toml", "[tools]\n", "[tools]\nnode   = \"24.18.0\"\n");
    let other = repo.outside().join("other-home");
    std::fs::create_dir_all(&other).expect("a folder is made");
    install_in(&repo, &other);
    repo.commit("node");
    expect_json(&repo, "install-json");
}
