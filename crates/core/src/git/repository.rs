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
    /// [`GitError::Failed`] when `folder` is not in a git repository.
    pub async fn top(sys: &dyn Sys, folder: &Path) -> Result<PathBuf, GitError> {
        let top = process::output(sys, folder, &["rev-parse", "--show-toplevel"]).await?;
        Ok(PathBuf::from(top.trim()))
    }

    /// The files of the repository below the root, from the root, with `/`
    /// between names. They are the files that git tracks, and the new files
    /// that it does not ignore.
    ///
    /// # Errors
    ///
    /// When git cannot list them.
    pub async fn files(&self) -> Result<Vec<String>, GitError> {
        let listed = process::output(
            self.sys,
            &self.root,
            &[
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ],
        )
        .await?;
        let mut files: Vec<String> = listed
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect();
        files.sort();
        files.dedup();
        Ok(files)
    }

    /// The files that git tracks below the root, from the root, with `/`
    /// between names.
    ///
    /// # Errors
    ///
    /// When git cannot list them.
    pub async fn tracked(&self) -> Result<Vec<String>, GitError> {
        let listed = process::output(self.sys, &self.root, &["ls-files", "-z", "--cached"]).await?;
        let mut files: Vec<String> = listed
            .split('\0')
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
            let object = format!("{commit}:{path}");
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

/// The commits of `git log --format=%x00%H %P --name-only`, each with its
/// first parent and its files.
fn parse_log(log: &str) -> Vec<Change> {
    let mut changes = Vec::new();
    for entry in log.split('\0').filter(|entry| !entry.trim().is_empty()) {
        let mut lines = entry.lines();
        let mut ids = lines.next().unwrap_or_default().split_whitespace();
        let Some(commit) = ids.next().and_then(|id| id.parse().ok()) else {
            continue;
        };
        let parent = ids.next().and_then(|id| id.parse().ok());
        let mut files: Vec<String> = lines
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        files.sort();
        files.dedup();
        changes.push(Change {
            commit,
            parent,
            files,
        });
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_reads_as_commits_with_their_files() {
        let log = "\0aaaa111\n\nc/index.html\n\0bbbb222 aaaa111\n\nd/prices.py\na/app.py\n";
        let changes = parse_log(log);
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].commit.as_str(), "aaaa111");
        assert_eq!(changes[0].parent, None);
        assert_eq!(changes[1].parent, Some(changes[0].commit.clone()));
        assert_eq!(changes[0].files, ["c/index.html"]);
        assert_eq!(changes[1].files, ["a/app.py", "d/prices.py"]);
    }

    #[test]
    fn a_file_at_a_commit_reads_as_its_bytes() {
        let mut world = urepo_sys::sim::World::new(3);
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
    }

    #[test]
    fn a_commit_with_no_file_has_an_empty_list() {
        let changes = parse_log("\0aaaa111\n");
        assert_eq!(changes.len(), 1);
        assert!(changes[0].files.is_empty());
    }
}
