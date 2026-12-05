//! The calls of the check side of the simulated GitHub: check runs and
//! the artifact `urepo-marks`. They belong to track C.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};

use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

use super::{Answer, GitHub, ok};

/// One check run.
pub(super) struct Run {
    sha: String,
    branch: String,
    event: String,
    marks: Value,
}

/// What the check side holds.
#[derive(Default)]
pub(super) struct Held {
    /// Each check run: its commit, its branch, its event, and its marks. A
    /// run has its place in this list, from 1, as its id.
    marks: Vec<Run>,
}

impl GitHub {
    /// Plays a check of `sha` on `main` that marks each of `projects` as
    /// passed.
    pub(crate) fn mark(&self, sha: &str, projects: &[&str]) {
        let marks: Vec<(&str, &str)> = projects
            .iter()
            .map(|project| (*project, "passed"))
            .collect();
        self.mark_states(sha, &marks);
    }

    /// Plays a check of `sha` on `main` that marks each project with its
    /// state, `passed` or `failed`.
    pub(crate) fn mark_states(&self, sha: &str, marks: &[(&str, &str)]) {
        self.mark_on(sha, "main", "push", marks);
    }

    /// Plays a check of `sha` on `branch` for `event`, with its marks.
    pub(crate) fn mark_on(&self, sha: &str, branch: &str, event: &str, marks: &[(&str, &str)]) {
        let marks: BTreeMap<&str, &str> = marks.iter().copied().collect();
        self.state().check.marks.push(Run {
            sha: sha.to_owned(),
            branch: branch.to_owned(),
            event: event.to_owned(),
            marks: json!(marks),
        });
    }
}

/// The answer to a call outside the repository, such as the download of an
/// artifact, or `None` when it is not a call of the check side.
pub(super) fn answer_outside(held: &Held, path: &str) -> Option<Answer> {
    let id = path.strip_prefix("/artifacts/")?.strip_suffix("/zip")?;
    let Run { marks, .. } = run(held, id)?;
    Some((200, archive(marks), "application/zip"))
}

/// The answer to a call of the repository, or `None` when it is not a call
/// of the check side.
pub(super) fn answer(
    held: &Held,
    method: &str,
    segments: &[&str],
    query: &BTreeMap<&str, &str>,
    base: &str,
) -> Option<Answer> {
    Some(match (method, segments) {
        ("GET", ["actions", "workflows", "check.yml", "runs"]) => {
            let sha = query.get("head_sha").copied().unwrap_or_default();
            let mut runs: Vec<Value> = held
                .marks
                .iter()
                .enumerate()
                .filter(|(_, run)| run.sha == sha)
                .map(|(index, run)| {
                    json!({"id": index + 1, "path": ".github/workflows/check.yml", "head_sha": run.sha, "head_branch": run.branch, "event": run.event})
                })
                .collect();
            runs.reverse();
            ok(&json!({"workflow_runs": runs}))
        }
        ("GET", ["actions", "runs", id, "artifacts"]) if run(held, id).is_some() => {
            ok(&json!({"artifacts": [{
                "id": id.parse::<u64>().unwrap_or_default(),
                "name": "urepo-marks",
                "expired": false,
                "archive_download_url": format!("{base}/artifacts/{id}/zip"),
            }]}))
        }
        _ => return None,
    })
}

/// The check run with the id `id`.
fn run<'state>(held: &'state Held, id: &str) -> Option<&'state Run> {
    let index: usize = id.parse().ok()?;
    held.marks.get(index.checked_sub(1)?)
}

/// The zip archive of the artifact `urepo-marks`, as the check workflow
/// uploads it.
fn archive(marks: &Value) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("marks.json", SimpleFileOptions::default())
        .expect("a zip archive takes a file");
    zip.write_all(&serde_json::to_vec(marks).unwrap_or_default())
        .expect("a zip archive takes bytes");
    zip.finish().expect("a zip archive finishes").into_inner()
}
