//! A worktree's identity and the names it gives to compose.

use std::path::PathBuf;

use serde::Serialize;

use crate::model::{ProjectName, Workspace, WorkspaceName};

/// The prefix of every compose project and network that urepo names.
const PREFIX: &str = "urepo";

/// One checkout of the workspace, which owns its stacks, its network and its
/// block of ports.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Worktree {
    /// The workspace's name.
    pub workspace: WorkspaceName,
    /// The absolute folder that holds the root file.
    pub folder: PathBuf,
    /// The first eight hexadecimal characters of the BLAKE3 hash of the
    /// absolute path.
    pub identifier: String,
    /// The Docker network that every stack of the worktree joins.
    pub network: String,
}

impl Worktree {
    /// The worktree whose root file is in `workspace.folder`.
    #[must_use]
    pub fn of(workspace: &Workspace) -> Self {
        let hash = blake3::hash(workspace.folder.to_string_lossy().as_bytes()).to_hex();
        let identifier = hash.as_str()[..8].to_owned();
        let network = format!("{PREFIX}-{}-{identifier}", part(workspace.name.as_str()));
        Self {
            workspace: workspace.name.clone(),
            folder: workspace.folder.clone(),
            identifier,
            network,
        }
    }

    /// The compose project name of the stack of `project`: the network's name
    /// and the project's name, joined by a hyphen.
    #[must_use]
    pub fn compose_project(&self, project: &ProjectName) -> String {
        format!("{}-{}", self.network, part(project.as_str()))
    }
}

/// Writes `text` as one part of a compose project name, which compose limits
/// to lowercase letters, digits, hyphens and underscores.
///
/// Lowercase letters, digits and `-` stay. Every other byte, `/` of a
/// project name and `.` and uppercase letters included, becomes `_` and the
/// two lowercase hexadecimal digits of the byte, so `hub/api` is `hub_2fapi`.
/// No part contains `_` any other way, so two texts never give one part, and
/// `hub-api` stays distinct from `hub/api`.
pub(crate) fn part(text: &str) -> String {
    let mut part = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' {
            part.push(char::from(byte));
        } else {
            part.push_str(&format!("_{byte:02x}"));
        }
    }
    part
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_keeps_what_compose_allows_and_escapes_the_rest() {
        assert_eq!(part("hub-api2"), "hub-api2");
        assert_eq!(part("hub/api"), "hub_2fapi");
        assert_eq!(part("Hub.v1_x"), "_48ub_2ev1_5fx");
    }

    #[test]
    fn two_names_never_give_one_part() {
        let names = ["hub/api", "hub-api", "hub_2fapi", "hub.api", "Hub/api"];
        let parts: std::collections::BTreeSet<String> =
            names.iter().map(|name| part(name)).collect();
        assert_eq!(parts.len(), names.len());
    }
}
