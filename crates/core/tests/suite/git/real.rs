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

        assert!(
            history
                .is_ancestor(&real, &first, "main")
                .await
                .expect("ancestry")
        );
        assert!(
            !history
                .is_ancestor(&real, &side, "main")
                .await
                .expect("ancestry")
        );

        let hub_file = Path::new("hub/a.txt");
        let at_first = history.file(&real, &first, hub_file).await.expect("show");
        assert_eq!(at_first.as_deref(), Some("one\n"));
        let at_third = history.file(&real, &third, hub_file).await.expect("show");
        assert_eq!(at_third.as_deref(), Some("three\n"));
        let absent = history
            .file(&real, &first, Path::new("portal/b.txt"))
            .await
            .expect("show");
        assert_eq!(absent, None);

        let origin = history.origin(&real).await.expect("origin");
        assert_eq!(origin, "git@github.com:acme/shop.git");

        let missing = commit("4444444444444444444444444444444444444444");
        let error = history.commits(&real, Some(&missing), &third, &hub).await;
        assert!(error.is_err(), "a commit the repository lacks is an error");

        let inner = Repository::new(&repository.join("hub"));
        let relative = inner
            .file(&real, &first, Path::new("a.txt"))
            .await
            .expect("show");
        assert_eq!(relative.as_deref(), Some("one\n"));
    });
}

#[test]
fn files_lists_the_tree_of_a_commit_under_folders() {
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
    write(&repository.join("api/hub/a b.proto"), "one\n");
    write(&repository.join("api/portal/c.proto"), "two\n");
    write(&repository.join("hub/main.rs"), "fn main() {}\n");
    run(&["add", "."]).expect("add");
    run(&["commit", "--quiet", "-m", "first"]).expect("commit");
    let first = commit(&run(&["rev-parse", "HEAD"]).expect("rev-parse"));
    run(&["rm", "--quiet", "api/portal/c.proto"]).expect("rm");
    run(&["commit", "--quiet", "-m", "second"]).expect("commit");
    let second = commit(&run(&["rev-parse", "HEAD"]).expect("rev-parse"));

    let history = Repository::new(repository);
    real.block_on(async {
        let api = [Path::new("api").to_path_buf()];
        let listed = history.files(&real, &first, &api).await.expect("ls-tree");
        assert_eq!(
            listed,
            [
                Path::new("api/hub/a b.proto"),
                Path::new("api/portal/c.proto")
            ]
        );
        let listed = history.files(&real, &second, &api).await.expect("ls-tree");
        assert_eq!(listed, [Path::new("api/hub/a b.proto")]);
        let whole = [Path::new("").to_path_buf()];
        let listed = history
            .files(&real, &second, &whole)
            .await
            .expect("ls-tree");
        assert_eq!(listed.len(), 2, "{listed:?}");
    });
}

/// A checkout of another commit holds that commit's files, with the workspace
/// root where it is in the repository, and `close` removes it; a checkout of
/// the commit the workspace has is the workspace itself.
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
