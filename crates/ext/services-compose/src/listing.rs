//! What `docker compose ps --format json` prints: one container of a
//! service on each line.

use serde::Deserialize;
use urepo_api::ServiceState;

/// One line of `docker compose ps --format json`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct Container {
    #[serde(default)]
    pub(crate) service: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    health: String,
    #[serde(default)]
    exit_code: i32,
    #[serde(default)]
    publishers: Option<Vec<Publisher>>,
}

/// A port of a container that is published on the host.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Publisher {
    #[serde(default)]
    published_port: u16,
}

impl Container {
    /// The state of its service.
    pub(crate) fn state(&self) -> ServiceState {
        match (self.state.as_str(), self.health.as_str()) {
            ("running", "" | "healthy") => ServiceState::Ready,
            ("running", "unhealthy") | ("dead", _) => ServiceState::Failed,
            ("running" | "restarting", _) => ServiceState::Starting,
            ("exited", _) if self.exit_code != 0 => ServiceState::Failed,
            _ => ServiceState::Stopped,
        }
    }

    /// The first port that it publishes on the host.
    pub(crate) fn port(&self) -> Option<u16> {
        self.publishers
            .iter()
            .flatten()
            .map(|publisher| publisher.published_port)
            .find(|port| *port != 0)
    }
}

/// The containers in `text`: one JSON object on each line from Compose
/// 2.21, and one array before that.
pub(crate) fn containers(text: &str) -> Result<Vec<Container>, serde_json::Error> {
    let trimmed = text.trim();
    if trimmed.starts_with('[') {
        serde_json::from_str(trimmed)
    } else {
        trimmed
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(serde_json::from_str)
            .collect()
    }
}

/// Whether the containers of `text` are all up: at least one runs, and each
/// one runs, healthy when it has a health check, or ended with status 0.
pub(crate) fn finished(text: &str) -> bool {
    let Ok(containers) = containers(text) else {
        return false;
    };
    containers
        .iter()
        .any(|container| container.state() == ServiceState::Ready)
        && containers.iter().all(|container| {
            container.state() == ServiceState::Ready
                || (container.state == "exited" && container.exit_code == 0)
        })
}
