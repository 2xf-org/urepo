//! A git repository, as the core reads it.

use std::path::{Path, PathBuf};

use urepo_api::{Change, Commit, History, HistoryError};
use urepo_sys::{BoxFuture, Sys};

use crate::git::process::{self, GitError};

/// The branch that checks mark and that deploys take builds from.
const MAIN: [&str; 2] = ["refs/remotes/origin/main", "refs/heads/main"];

/// The git repository that holds the root of a urepo repository.
pub struct Repository<'sys> {
    sys: &'sys dyn Sys,
    root: PathBuf,
}

impl<'sys> Repository<'sys> {
    /// The repository whose root is `root`, the folder of `urepo.toml`.
    #[must_use]
    pub fn new(sys: &'sys dyn Sys, root: PathBuf) -> Self {
        Self { sys, root }
    }

    /// The top folder of the git repository that holds `folder`.
    ///
    /// # Errors
    ///
    /// [`GitError::NotARepository`] when `folder` is not in a git
    /// repository, and the errors of a git that does not start.
    pub async fn top(sys: &dyn Sys, folder: &Path) -> Result<PathBuf, GitError> {
        match process::output(sys, folder, &["rev-parse", "--show-toplevel"]).await {
            Ok(top) => Ok(PathBuf::from(top.trim())),
            Err(GitError::Failed { .. }) => Err(GitError::NotARepository),
            Err(error) => Err(error),
        }
    }

    /// The name of the repository that holds `top`: the last part of the
    /// address of the remote `origin`, without `.git`, or else the folder of
    /// the main checkout, which a worktree shares.
    pub async fn name(sys: &dyn Sys, top: &Path) -> Option<String> {
        let remote = process::output(sys, top, &["remote", "get-url", "origin"])
            .await
            .ok()
            .and_then(|remote| {
                let remote = remote.trim().trim_end_matches('/');
                let remote = remote.strip_suffix(".git").unwrap_or(remote);
                remote
                    .rsplit(['/', ':'])
                    .next()
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
            });
        if remote.is_some() {
            return remote;
        }
        let common = process::output(
            sys,
            top,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .await
        .ok()?;
        let common = PathBuf::from(common.trim());
        let folder = if common.file_name().is_some_and(|name| name == ".git") {
            common.parent()?.to_path_buf()
        } else {
            common
        };
        folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }

    /// The files of the repository below the root, from the root, with `/`
    /// between names. They are the files that git tracks, and the new files
    /// that it does not ignore. A submodule, or a repository inside this
    /// one, is one entry: its folder.
    ///
    /// # Errors
    ///
    /// When git cannot list them.
    pub async fn files(&self) -> Result<Vec<String>, GitError> {
        self.list(&["--cached", "--others", "--exclude-standard"])
            .await
    }

    /// The files that git tracks below the root, from the root, with `/`
    /// between names.
    ///
    /// # Errors
    ///
    /// When git cannot list them.
    pub async fn tracked(&self) -> Result<Vec<String>, GitError> {
        self.list(&["--cached"]).await
    }

    /// Whether the clone has only a part of the history, such as a clone
    /// with `--depth 1`.
    ///
    /// # Errors
    ///
    /// When git cannot tell.
    pub async fn is_shallow(&self) -> Result<bool, GitError> {
        let shallow = process::output(
            self.sys,
            &self.root,
            &["rev-parse", "--is-shallow-repository"],
        )
        .await?;
        Ok(shallow.trim() == "true")
    }

    /// The paths of `git ls-files -z` with `kinds`, sorted, each once, and
    /// with no `/` at the end of a folder.
    async fn list(&self, kinds: &[&str]) -> Result<Vec<String>, GitError> {
        let mut arguments = vec!["ls-files", "-z"];
        arguments.extend_from_slice(kinds);
        let listed = process::output(self.sys, &self.root, &arguments).await?;
        let mut files: Vec<String> = listed
            .split('\0')
            .map(|path| path.trim_end_matches('/'))
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect();
        files.sort();
        files.dedup();
        Ok(files)
    }

    async fn commit(&self, reference: &str) -> Result<Option<Commit>, GitError> {
        let verified = format!("{reference}^{{commit}}");
        let ran = process::run(
            self.sys,
            &self.root,
            &["rev-parse", "--verify", "--quiet", &verified],
        )
        .await?;
        if !ran.succeeded {
            return Ok(None);
        }
        let commit = ran.stdout.trim().parse().map_err(|_| GitError::Failed {
            arguments: format!("rev-parse {verified}"),
            reason: format!("it printed {:?}", ran.stdout.trim()),
        })?;
        Ok(Some(commit))
    }

    async fn main_commit(&self) -> Result<Commit, HistoryError> {
        for reference in MAIN {
            if let Some(commit) = self.commit(reference).await? {
                return Ok(commit);
            }
        }
        Err(HistoryError {
            message: "the repository has no branch main\n  fix: git fetch origin main".to_owned(),
        })
    }
}

impl History for Repository<'_> {
    fn checkout<'a>(&'a self) -> BoxFuture<'a, Result<Commit, HistoryError>> {
        Box::pin(async move {
            self.commit("HEAD").await?.ok_or_else(|| HistoryError {
                message: "the repository has no commit\n  fix: git commit".to_owned(),
            })
        })
    }

    fn main<'a>(&'a self) -> BoxFuture<'a, Result<Commit, HistoryError>> {
        Box::pin(self.main_commit())
    }

    fn files<'a>(&'a self) -> BoxFuture<'a, Result<Vec<String>, HistoryError>> {
        Box::pin(async move { Ok(Repository::files(self).await?) })
    }

    fn changes<'a>(
        &'a self,
        since: Option<&'a Commit>,
        until: &'a Commit,
    ) -> BoxFuture<'a, Result<Vec<Change>, HistoryError>> {
        Box::pin(async move {
            let range = match since {
                Some(since) => format!("{since}..{until}"),
                None => until.to_string(),
            };
            let log = process::output(
                self.sys,
                &self.root,
                &[
                    "log",
                    "--first-parent",
                    "-m",
                    "--reverse",
                    "--relative",
                    "--no-renames",
                    "--name-only",
                    "-z",
                    "--format=%x00%H %P",
                    &range,
                ],
            )
            .await
            .map_err(|error| HistoryError {
                message: format!("{error}\n  fix: git fetch origin main"),
            })?;
            Ok(parse_log(&log))
        })
    }

    fn read<'a>(
        &'a self,
        commit: &'a Commit,
        path: &'a str,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, HistoryError>> {
        Box::pin(async move {
            let object = format!("{commit}:./{path}");
            let ran = process::run(self.sys, &self.root, &["cat-file", "-e", &object]).await?;
            if !ran.succeeded {
                return Ok(None);
            }
            let ran = process::run(self.sys, &self.root, &["show", &object]).await?;
            if !ran.succeeded {
                return Err(GitError::Failed {
                    arguments: format!("show {object}"),
                    reason: ran.stderr,
                }
                .into());
            }
            Ok(Some(ran.bytes))
        })
    }

    fn tree<'a>(
        &'a self,
        commit: &'a Commit,
        folder: &'a Path,
    ) -> BoxFuture<'a, Result<PathBuf, HistoryError>> {
        Box::pin(async move {
            let top = Self::top(self.sys, &self.root).await?;
            let prefix =
                process::output(self.sys, &self.root, &["rev-parse", "--show-prefix"]).await?;
            let top = top.to_string_lossy();
            let into = folder.to_string_lossy();
            process::output(
                self.sys,
                &self.root,
                &["clone", "--quiet", "--shared", "--no-checkout", &top, &into],
            )
            .await?;
            process::output(
                self.sys,
                folder,
                &["checkout", "--quiet", "--detach", commit.as_str()],
            )
            .await?;
            Ok(folder.join(prefix.trim()))
        })
    }

    fn commits<'a>(&'a self, digits: &'a str) -> BoxFuture<'a, Result<Vec<Commit>, HistoryError>> {
        Box::pin(async move {
            let prefix = format!("--disambiguate={digits}");
            let ran = process::run(self.sys, &self.root, &["rev-parse", &prefix]).await?;
            let mut found = Vec::new();
            for object in ran
                .stdout
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
            {
                if let Some(commit) = self.commit(object).await?
                    && commit.as_str() == object
                    && !found.contains(&commit)
                {
                    found.push(commit);
                }
            }
            Ok(found)
        })
    }

    fn on_main<'a>(&'a self, commit: &'a Commit) -> BoxFuture<'a, Result<bool, HistoryError>> {
        Box::pin(async move {
            let main = self.main_commit().await?;
            let ran = process::run(
                self.sys,
                &self.root,
                &[
                    "merge-base",
                    "--is-ancestor",
                    commit.as_str(),
                    main.as_str(),
                ],
            )
            .await?;
            Ok(ran.succeeded)
        })
    }
}

/// The commits of `git log -z --format=%x00%H %P --name-only`, each with
/// its first parent and its files. Each name is whole: `-z` keeps git from
/// quoting a name with a byte that is not ASCII, a tab, or a quote.
///
/// The log is a list of fields, each ended by a NUL. An empty field comes
/// before the field of each commit. The first name of a commit comes after
/// a line break.
fn parse_log(log: &str) -> Vec<Change> {
    let mut changes: Vec<Change> = Vec::new();
    let mut header = true;
    for field in log.split('\0') {
        if field.is_empty() {
            header = true;
            continue;
        }
        if header {
            header = false;
            let mut ids = field.split_whitespace();
            let Some(commit) = ids.next().and_then(|id| id.parse().ok()) else {
                continue;
            };
            let parent = ids.next().and_then(|id| id.parse().ok());
            changes.push(Change {
                commit,
                parent,
                files: Vec::new(),
            });
            continue;
        }
        let name = field.strip_prefix('\n').unwrap_or(field);
        if let Some(change) = changes.last_mut()
            && !name.is_empty()
        {
            change.files.push(name.to_owned());
        }
    }
    for change in &mut changes {
        change.files.sort();
        change.files.dedup();
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_reads_as_commits_with_their_files() {
        let log = "\0aaaa111 \0\nc/index.html\0\0bbbb222 aaaa111\0\nd/prices.py\0a/app.py\0";
        let changes = parse_log(log);
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].commit.as_str(), "aaaa111");
        assert_eq!(changes[0].parent, None);
        assert_eq!(changes[1].parent, Some(changes[0].commit.clone()));
        assert_eq!(changes[0].files, ["c/index.html"]);
        assert_eq!(changes[1].files, ["a/app.py", "d/prices.py"]);
    }

    #[test]
    fn with_no_path_the_error_says_so_and_out_of_a_repository_it_says_that() {
        urepo_sys::sim::check(|world| {
            world.files_mut().create_folder("/repo");
            world.process(|invocation| {
                invocation.variable("PATH")?;
                Some(urepo_sys::sim::Behaviour::exit(128).stderr("fatal: not a git repository"))
            });
            let top = |world: &mut urepo_sys::sim::World| {
                world
                    .run(async |sys| Repository::top(sys, Path::new("/repo")).await)
                    .finished()
                    .unwrap()
            };
            let error = top(world).unwrap_err();
            assert_eq!(error, GitError::NoPath);
            assert!(error.to_string().contains("fix: set PATH"), "{error}");
            world.set_variable("PATH", "/usr/bin");
            assert_eq!(top(world), Err(GitError::NotARepository));
        });
    }

    #[test]
    fn a_file_at_a_commit_reads_as_its_bytes() {
        urepo_sys::sim::check(|world| {
            world.files_mut().create_folder("/repo");
            world.process(|invocation| {
                let show = invocation.command.arguments.first().map(String::as_str) == Some("show");
                Some(if show {
                    urepo_sys::sim::Behaviour::exit(0).stdout(vec![0xff, 0xfe, b'\n'])
                } else {
                    urepo_sys::sim::Behaviour::exit(0)
                })
            });
            let read = world
                .run(async |sys| {
                    let repository = Repository::new(sys, PathBuf::from("/repo"));
                    let commit: Commit = "3e1f0c2".parse().unwrap();
                    repository.read(&commit, "logo.png").await.unwrap()
                })
                .finished()
                .unwrap();
            assert_eq!(read, Some(vec![0xff, 0xfe, b'\n']));
        });
    }

    /// The tree of a commit is a clone of its own in the new folder, at
    /// that commit: git writes nothing in the folder of the repository.
    #[test]
    fn the_tree_of_a_commit_is_a_clone_in_its_own_folder() {
        urepo_sys::sim::check(|world| {
            world.files_mut().create_folder("/work/acme");
            let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let seen = calls.clone();
            world.process(move |invocation| {
                let arguments = invocation.command.arguments.join(" ");
                seen.lock().unwrap().push(format!(
                    "{} in {}",
                    arguments,
                    invocation.command.folder.display()
                ));
                Some(match arguments.as_str() {
                    "rev-parse --show-toplevel" => {
                        urepo_sys::sim::Behaviour::exit(0).stdout(b"/work\n".to_vec())
                    }
                    "rev-parse --show-prefix" => {
                        urepo_sys::sim::Behaviour::exit(0).stdout(b"acme/\n".to_vec())
                    }
                    _ => urepo_sys::sim::Behaviour::exit(0),
                })
            });
            let root = world
                .run(async |sys| {
                    let repository = Repository::new(sys, PathBuf::from("/work/acme"));
                    let commit: Commit = "8d2c7f0".parse().unwrap();
                    repository
                        .tree(&commit, Path::new("/tmp/tree"))
                        .await
                        .unwrap()
                })
                .finished()
                .unwrap();
            assert_eq!(root, PathBuf::from("/tmp/tree/acme"));
            assert_eq!(
                calls.lock().unwrap()[2..],
                [
                    "clone --quiet --shared --no-checkout /work /tmp/tree in /work/acme".to_owned(),
                    "checkout --quiet --detach 8d2c7f0 in /tmp/tree".to_owned(),
                ]
            );
        });
    }

    #[test]
    fn a_commit_with_no_file_has_an_empty_list() {
        let changes = parse_log("\0aaaa111 \0\0bbbb222 aaaa111\0\nd/x.py\0");
        assert_eq!(changes.len(), 2);
        assert!(changes[0].files.is_empty());
        assert_eq!(changes[1].files, ["d/x.py"]);
        let changes = parse_log("\0aaaa111 \0");
        assert_eq!(changes.len(), 1);
        assert!(changes[0].files.is_empty());
    }

    /// git quotes a name with a byte that is not ASCII, a tab, or a quote,
    /// unless it is asked for `-z`. Each such name reaches the project that
    /// holds it whole.
    #[test]
    fn a_name_that_git_would_quote_reads_whole() {
        urepo_sys::sim::check(|world| {
            world.files_mut().create_folder("/repo");
            world.process(|invocation| {
                let arguments = &invocation.command.arguments;
                if arguments.first().map(String::as_str) != Some("log") {
                    return Some(urepo_sys::sim::Behaviour::exit(1));
                }
                let quiet = arguments.iter().any(|argument| argument == "-z");
                Some(if quiet {
                    urepo_sys::sim::Behaviour::exit(0)
                        .stdout("\0aaaa111 \0\nd/caf\u{e9}.py\0d/tab\tx.py\0d/\"q\".py\0")
                } else {
                    urepo_sys::sim::Behaviour::exit(0)
                        .stdout("\0aaaa111 \n\n\"d/caf\\303\\251.py\"\n")
                })
            });
            let changes = world
                .run(async |sys| {
                    let repository = Repository::new(sys, PathBuf::from("/repo"));
                    let until: Commit = "aaaa111".parse().unwrap();
                    repository.changes(None, &until).await.unwrap()
                })
                .finished()
                .unwrap();
            assert_eq!(
                changes[0].files,
                ["d/\"q\".py", "d/caf\u{e9}.py", "d/tab\tx.py"]
            );
        });
    }

    #[test]
    fn a_file_at_a_commit_is_read_from_the_root_of_urepo() {
        urepo_sys::sim::check(|world| {
            world.files_mut().create_folder("/repo");
            let asked: std::sync::Arc<std::sync::Mutex<Vec<String>>> = std::sync::Arc::default();
            let seen = std::sync::Arc::clone(&asked);
            world.process(move |invocation| {
                seen.lock()
                    .unwrap()
                    .extend(invocation.command.arguments.last().cloned());
                Some(urepo_sys::sim::Behaviour::exit(0))
            });
            world
                .run(async |sys| {
                    let repository = Repository::new(sys, PathBuf::from("/repo"));
                    let commit: Commit = "3e1f0c2".parse().unwrap();
                    repository.read(&commit, "urepo.toml").await.unwrap()
                })
                .finished()
                .unwrap();
            assert!(
                asked
                    .lock()
                    .unwrap()
                    .iter()
                    .all(|object| object == "3e1f0c2:./urepo.toml"),
                "{asked:?}"
            );
        });
    }
}
