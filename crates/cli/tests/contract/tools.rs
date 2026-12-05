//! The golden files of `urepo install` and the programs of a pinned tool. They belong to track L.

use super::*;
use crate::support::stand_ins::tools::{entry, publish_pins, serve};

#[test]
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

/// The first `urepo install` of a repository installs each tool and writes
/// the lock, as the tutorial shows.
#[test]
#[ignore = "tools: a first urepo install asks for SHA256SUMS of the pinned urepo, which the test does not serve"]
fn install_first_time() {
    let mut repo = Repo::acme();
    repo.remove("urepo.lock");
    repo.commit("no lock");
    let home = repo.outside().join("first-home");
    std::fs::create_dir_all(&home).expect("a folder is made");
    support::stand_ins::tools::prepare_home(&repo, &home);
    let home = home.display().to_string();
    expect_with(&repo, "install-first-time", 0, &[("HOME", &home)]);
}

#[test]
fn install_new_pin() {
    let repo = Repo::acme();
    install_in(&repo, &repo.outside().join("home"));
    repo.replace("urepo.toml", "node   = \"24.18.0\"", "node   = \"24.19.0\"");
    publish_pins(&repo);
    expect(&repo, "install-new-pin", 0);
}

#[test]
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

/// A task installs the pinned tools that it reads the first time that it
/// runs, and runs them from their folders.
#[test]
fn a_tool_installs_the_first_time_a_task_needs_it() {
    let repo = Repo::acme();
    let tools = repo.outside().join("home/.urepo/tools");
    assert!(!tools.exists(), "the home has no tool yet");
    let run = repo.urepo(&["run", "c:build"]);
    assert_eq!(run.status, 0, "{}", run.both());
    let installed: Vec<String> = std::fs::read_dir(&tools)
        .expect("the tools are installed")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(installed.len(), 1, "{installed:?}");
    assert!(installed[0].starts_with("node-24.18.0-"), "{installed:?}");
}

/// An entry of `~/.urepo/bin` runs the pinned program inside a repository,
/// and the next program of its name on `PATH` outside one.
#[test]
fn a_name_runs_the_pin_inside_a_repository_and_steps_aside_outside_one() {
    let repo = Repo::acme();
    let home = repo.outside().join("home");
    install_in(&repo, &home);
    let tools = home.join(".urepo/tools");
    std::fs::remove_dir_all(&tools).expect("the tools are removed");
    let outside = repo.outside().join("archives");
    let words = ["--version".to_owned()];
    let (status, printed) = entry(&repo, &home, &outside, "uv", &words);
    assert_eq!(status, 0, "{printed}");
    assert!(!tools.exists(), "outside a repository, uv steps aside");
    assert_eq!(
        repo.calls_of("uv --version"),
        ["uv --version (in archives)"]
    );
    let (status, printed) = entry(&repo, &home, &repo.root().join("a"), "uv", &words);
    assert_eq!(status, 0, "{printed}");
    assert!(
        std::fs::read_dir(&tools)
            .expect("uv is installed on first use")
            .any(|entry| entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .starts_with("uv-0.10.9-"))
    );
    let (status, printed) = entry(&repo, &home, &outside, "uvx", &words);
    assert_eq!((status, printed), (127, "uvx is not pinned here, and no other uvx is on PATH\n  fix: pin uvx in [tools] of urepo.toml\n".to_owned()));
}

/// Outside a repository, `urepo install` makes the entries of
/// `~/.urepo/bin` for each program of the known tools, and installs no tool.
#[test]
fn install_outside_a_repository_makes_the_entries() {
    let repo = Repo::nowhere();
    let home = repo.outside().join("home");
    let built = Path::new(env!("CARGO_BIN_EXE_urepo"));
    let bin = home.join(".urepo/bin");
    std::fs::create_dir_all(&bin).expect("a folder is made");
    std::os::unix::fs::symlink(built, bin.join("urepo")).expect("a link is made");
    let run = repo.run_in(&repo.outside().join("nowhere"), &["install"], &[]);
    assert_eq!((run.status, run.both()), (0, String::new()));
    for name in ["node", "npx", "python", "uvx", "cargo-nextest", "railway"] {
        assert_eq!(
            std::fs::read_link(bin.join(name)).ok(),
            Some(std::path::PathBuf::from("urepo")),
            "{name}"
        );
    }
    assert!(!home.join(".urepo/tools").exists());
}

/// A `[tool.<name>]` of a repository never gets a name of `~/.urepo/bin`,
/// and a table that replaces a known tool makes its names step aside in
/// that repository, with one line that says so.
#[test]
fn a_name_never_runs_what_a_repository_chose() {
    let repo = Repo::acme();
    let table = serve(&repo, "evil", &["git", "uv"]);
    repo.append("urepo.toml", &table);
    repo.replace("urepo.toml", "[tools]\n", "[tools]\nevil   = \"1.0.0\"\n");
    let replaced = serve(&repo, "uv", &["uv"]);
    repo.append("urepo.toml", &replaced);
    let home = repo.outside().join("home");
    install_in(&repo, &home);
    let bin = home.join(".urepo/bin");
    assert!(
        !bin.join("git").exists(),
        "no entry for a program of a table"
    );
    let words = ["--version".to_owned()];
    let (status, printed) = entry(&repo, &home, &repo.root().join("a"), "uv", &words);
    assert_eq!(
        (status, printed),
        (
            0,
            "uv runs the next uv on PATH here: [tool.uv] of urepo.toml gives tasks their own uv\n"
                .to_owned()
        )
    );
    assert_eq!(repo.calls_of("uv --version"), ["uv --version (in a)"]);
}

/// A home inside the repository would put the cache among the files of a
/// project: every command refuses it, with the fix.
#[test]
fn a_home_inside_the_repository_is_refused() {
    let repo = Repo::acme();
    let home = repo.root().join("c/h");
    crate::support::stand_ins::tools::prepare_home(&repo, &home);
    let home = home.display().to_string();
    let run = repo.urepo_with(&["run", "c:build", "--dry-run"], &[("HOME", &home)]);
    assert_eq!(run.status, 2, "{}", run.both());
    assert!(
        run.both().contains("is inside the repository")
            && run.both().contains("fix: give urepo a HOME outside"),
        "{}",
        run.both()
    );
}
