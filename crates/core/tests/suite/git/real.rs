//! `Repository` against a real repository made in a temporary folder, with the
//! real `Sys` and the real `git`. It skips itself when `git` is not on the
//! caller's `PATH`.
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "these tests run the real `git` on a real disk"
)]

use std::path::Path;

use urepo_core::git::Repository;
use urepo_core::model::Commit;
use urepo_sys::real::Real;
use urepo_sys::{Command, Input, Output, Sys};

/// Runs `git` in `folder` with `arguments` and returns what it printed.
/// The home folder is `home`, so that no configuration of the caller reaches
/// the test.
fn git(real: &Real, folder: &Path, home: &Path, arguments: &[&str]) -> Option<String> {
    let mut variables: std::collections::BTreeMap<String, String> = real
        .variable("PATH")
        .map(|path| ("PATH".to_owned(), path))
        .into_iter()
        .collect();
    variables.insert("HOME".to_owned(), home.to_string_lossy().into_owned());
    let mut full: Vec<String> = ["-c", "user.name=test", "-c", "user.email=test@example.test"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    full.extend(["-c", "commit.gpgsign=false"].map(str::to_owned));
    full.extend(arguments.iter().map(|argument| (*argument).to_owned()));
    let command = Command {
        program: "git".to_owned(),
        arguments: full,
        folder: folder.to_path_buf(),
        variables,
        input: Input::Closed,
        output: Output::Captured,
    };
    let mut child = real.spawn(command).ok()?;
    real.block_on(async {
        let finished = child.finish().await.ok()?;
        finished.exit.success().then(|| {
            String::from_utf8_lossy(&finished.stdout())
                .trim()
                .to_owned()
        })
    })
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a file has a folder")).expect("folder");
    std::fs::write(path, text).expect("file");
}

fn commit(text: &str) -> Commit {
    text.parse().expect("git prints a valid commit")
}

#[test]
fn history_answers_match_what_real_git_has() {
    let real = Real::new().expect("the runtime starts");
    let root = tempfile::tempdir().expect("a temporary folder");
    let home = tempfile::tempdir().expect("a temporary home");
    let repository = root.path();
    if git(&real, repository, home.path(), &["--version"]).is_none() {
        eprintln!("skipped: git is not on the PATH");
        return;
    }
    let run = |arguments: &[&str]| git(&real, repository, home.path(), arguments);
    run(&["init", "--quiet", "-b", "main"]).expect("git init");
    write(&repository.join("hub/a.txt"), "one\n");
    run(&["add", "."]).expect("add");
    run(&["commit", "--quiet", "-m", "hub one"]).expect("commit");
    let first = commit(&run(&["rev-parse", "HEAD"]).expect("rev-parse"));
    write(&repository.join("portal/b.txt"), "two\n");
    run(&["add", "."]).expect("add");
    run(&["commit", "--quiet", "-m", "portal two"]).expect("commit");
    let second = commit(&run(&["rev-parse", "HEAD"]).expect("rev-parse"));
    write(&repository.join("hub/a.txt"), "three\n");
    run(&["add", "."]).expect("add");
    run(&["commit", "--quiet", "-m", "hub three"]).expect("commit");
    let third = commit(&run(&["rev-parse", "HEAD"]).expect("rev-parse"));
    run(&["checkout", "--quiet", "-b", "side", first.as_str()]).expect("branch");
    write(&repository.join("side.txt"), "side\n");
    run(&["add", "."]).expect("add");
    run(&["commit", "--quiet", "-m", "side"]).expect("commit");
    let side = commit(&run(&["rev-parse", "HEAD"]).expect("rev-parse"));
    run(&["checkout", "--quiet", "main"]).expect("checkout");
    run(&["remote", "add", "origin", "git@github.com:acme/shop.git"]).expect("remote");

    let history = Repository::new(repository);
    real.block_on(async {
        let hub = [Path::new("hub").to_path_buf()];
        let listed = history
            .commits(&real, None, &third, &hub)
            .await
            .expect("log");
        assert_eq!(listed, [third.clone(), first.clone()]);

        let portal = [Path::new("portal").to_path_buf()];
        let listed = history
            .commits(&real, Some(&first), &third, &portal)
            .await
            .expect("log");
        assert_eq!(listed, std::slice::from_ref(&second));

        let whole = [Path::new("").to_path_buf()];
        let listed = history
            .commits(&real, None, &third, &whole)
            .await
            .expect("log");
        assert_eq!(listed, [third.clone(), second.clone(), first.clone()]);

        let short = commit(&first.as_str()[..10]);
        assert_eq!(
            history
                .on_branch(&real, &short, "main")
                .await
                .expect("ancestry"),
            Some(first.clone())
        );
        assert_eq!(
            history
                .on_branch(&real, &side, "main")
                .await
                .expect("ancestry"),
            None
        );

        let origin = history.origin(&real).await.expect("origin");
        assert_eq!(origin, "git@github.com:acme/shop.git");

        let missing = commit("4444444444444444444444444444444444444444");
        let error = history.commits(&real, Some(&missing), &third, &hub).await;
        assert!(error.is_err(), "a commit the repository lacks is an error");
    });
}

#[test]
fn a_checkout_holds_the_commits_tree_until_it_is_closed() {
    let real = Real::new().expect("the runtime starts");
    let root = tempfile::tempdir().expect("a temporary folder");
    let home = tempfile::tempdir().expect("a temporary home");
    let repository = root.path();
    if git(&real, repository, home.path(), &["--version"]).is_none() {
        eprintln!("skipped: git is not on the PATH");
        return;
    }
    let run = |arguments: &[&str]| git(&real, repository, home.path(), arguments);
    run(&["init", "--quiet", "-b", "main"]).expect("git init");
    write(&repository.join("apps/hub/a.txt"), "one\n");
    run(&["add", "."]).expect("add");
    run(&["commit", "--quiet", "-m", "one"]).expect("commit");
    let first = commit(&run(&["rev-parse", "HEAD"]).expect("rev-parse"));
    write(&repository.join("apps/hub/a.txt"), "two\n");
    run(&["add", "."]).expect("add");
    run(&["commit", "--quiet", "-m", "two"]).expect("commit");
    let second = commit(&run(&["rev-parse", "HEAD"]).expect("rev-parse"));

    let history = Repository::new(&repository.join("apps"));
    real.block_on(async {
        let head = history.checkout(&real, &second).await.expect("checkout");
        assert_eq!(head, None, "the workspace is at the second commit");

        let tree = history
            .checkout(&real, &first)
            .await
            .expect("checkout")
            .expect("the first commit is checked out beside the workspace");
        assert!(tree.ends_with("apps"), "{}", tree.display());
        // Git on Windows may check the file out with CRLF line endings.
        let text = std::fs::read_to_string(tree.join("hub/a.txt")).expect("the tree's file");
        assert_eq!(text.trim_end(), "one");

        history.close(&real, &tree).await.expect("close");
        assert!(!tree.exists(), "the tree is removed");
        let workspace = std::fs::read_to_string(repository.join("apps/hub/a.txt")).expect("file");
        assert_eq!(workspace, "two\n");
    });
}
