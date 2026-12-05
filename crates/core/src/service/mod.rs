//! Services: the local services of the projects of one worktree, and the
//! ports of the worktree, as [`urepo_api::Ports`].
//!
//! A worktree claims a block of ports the first time that it needs one, and
//! keeps the block until `urepo down` gives it back or its folder is gone. Each name of `ports` gets the
//! next port of the block. All the services of a worktree are one group of
//! the services extension, so two worktrees run them side by side.

mod claim;
mod error;
mod ports;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use futures::future::{self, Either};
use urepo_api::{
    ExtensionError, Port, Ports, Project, ServiceState, ServiceStatus, ServicesQuestion, path,
};
use urepo_sys::{BoxFuture, Chunk, Signal};

pub use self::error::ServiceError;
use crate::checkout::Checkout;
use crate::hash;

/// The local services and the ports of the worktree of `checkout`.
#[must_use]
pub fn open<'checkout>(checkout: &Checkout<'checkout>) -> Local<'checkout> {
    Local {
        checkout: *checkout,
    }
}

/// The local services and the ports of one worktree.
pub struct Local<'checkout> {
    checkout: Checkout<'checkout>,
}

/// One service, as `urepo up` and `urepo down` show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    /// The name of the service, such as `db`.
    pub service: String,
    /// Where it answers, such as `localhost:20418`, or `None`.
    pub address: Option<String>,
    /// Its state.
    pub state: ServiceState,
}

impl<'checkout> Local<'checkout> {
    /// The projects whose services `urepo up` starts: `name` and the projects
    /// that it runs with, or with no name each project below `folder`, a
    /// folder from the root. Only the projects with a file of services are
    /// in the list.
    ///
    /// # Errors
    ///
    /// When `name` is not a project, when `with` names a project that is not
    /// there, and when no project of the list has a file of services.
    pub fn select(
        &self,
        name: Option<&str>,
        folder: &str,
    ) -> Result<Vec<&'checkout Project>, ServiceError> {
        let projects = self.checkout.projects;
        let mut wanted: Vec<&Project> = match name {
            Some(name) => vec![
                projects
                    .iter()
                    .find(|project| project.name == name)
                    .ok_or_else(|| ServiceError::NotAProject {
                        name: name.to_owned(),
                    })?,
            ],
            None => projects
                .iter()
                .filter(|project| project.services.is_some() && path::inside(&project.path, folder))
                .collect(),
        };
        let mut seen: BTreeSet<&str> = wanted.iter().map(|project| project.name.as_str()).collect();
        let mut next = 0;
        while let Some(project) = wanted.get(next).copied() {
            next += 1;
            for with in project.services.iter().flat_map(|services| &services.with) {
                let found = projects
                    .iter()
                    .find(|other| &other.name == with)
                    .ok_or_else(|| ServiceError::WithUnknown {
                        project: project.name.clone(),
                        with: with.clone(),
                    })?;
                if seen.insert(&found.name) {
                    wanted.push(found);
                }
            }
        }
        let selected: Vec<&Project> = projects
            .iter()
            .filter(|project| seen.contains(project.name.as_str()) && compose(project).is_some())
            .collect();
        if selected.is_empty() {
            return Err(match name {
                Some(name) => ServiceError::NoServices {
                    name: name.to_owned(),
                },
                None => ServiceError::NoneBelow,
            });
        }
        Ok(selected)
    }

    /// Starts the services of `selected`, waits until they are ready, and
    /// says the state of each.
    ///
    /// # Errors
    ///
    /// When the worktree gets no ports, or when the extension fails.
    pub async fn up(&self, selected: &[&Project]) -> Result<Vec<Service>, ServiceError> {
        let question = self.question(selected).await?;
        let services = &self.checkout.extensions.services;
        services.up(self.checkout.sys, &question).await?;
        let statuses = services.status(self.checkout.sys, &question).await?;
        Ok(shown(statuses, &question.ports))
    }

    /// Stops every service of the worktree, says the state of each, and
    /// gives back the block of ports of the worktree.
    ///
    /// # Errors
    ///
    /// When the worktree gets no ports, or when the extension fails.
    pub async fn down(&self) -> Result<Vec<Service>, ServiceError> {
        let all: Vec<&Project> = self
            .checkout
            .projects
            .iter()
            .filter(|project| compose(project).is_some())
            .collect();
        if all.is_empty() {
            return Ok(Vec::new());
        }
        let question = self.question(&all).await?;
        let services = &self.checkout.extensions.services;
        services.down(self.checkout.sys, &question).await?;
        let statuses = services.status(self.checkout.sys, &question).await?;
        let root = self.checkout.root.to_string_lossy();
        claim::release(self.checkout.sys, &self.checkout.home.join("ports"), &root)?;
        Ok(shown(statuses, &question.ports))
    }

    /// Follows the logs of the services of `selected`, and gives `each` all
    /// that they write, until the logs end or something asks urepo to stop.
    /// It returns that signal, or `None` when the logs ended.
    ///
    /// # Errors
    ///
    /// When the logs cannot be followed.
    pub async fn follow(
        &self,
        selected: &[&Project],
        each: impl FnMut(Chunk) + Send,
    ) -> Result<Option<Signal>, ServiceError> {
        let question = self.question(selected).await?;
        let sys = self.checkout.sys;
        let mut child = self.checkout.extensions.services.logs(sys, &question)?;
        let ended = {
            let logs = child.follow(each);
            let signal = sys.signal();
            match future::select(Box::pin(logs), signal).await {
                Either::Left((exit, _)) => Either::Left(exit),
                Either::Right((signal, _)) => Either::Right(signal),
            }
        };
        match ended {
            Either::Left(exit) => {
                exit?;
                Ok(None)
            }
            Either::Right(signal) => {
                child.stop()?;
                Ok(Some(signal))
            }
        }
    }

    /// The question of the services of `selected`, with the ports of every
    /// project.
    async fn question(&self, selected: &[&Project]) -> Result<ServicesQuestion, ServiceError> {
        let ports = self.claimed(self.checkout.projects)?;
        Ok(ServicesQuestion {
            root: self.checkout.root.to_path_buf(),
            worktree: self.worktree(),
            files: selected
                .iter()
                .filter_map(|project| compose(project))
                .collect(),
            ports,
        })
    }

    /// The name of the group of the services of this worktree:
    /// `urepo-<name>-<eight digits of the root>`, in lower case, with `_` for
    /// each character that is not a letter, a digit, or `-`.
    fn worktree(&self) -> String {
        let root = self.checkout.root.to_string_lossy();
        let digest = hash::bytes(root.as_bytes());
        let name: String = self
            .checkout
            .config
            .name
            .chars()
            .map(|character| match character.to_ascii_lowercase() {
                letter @ ('a'..='z' | '0'..='9' | '-') => letter,
                _ => '_',
            })
            .collect();
        format!("urepo-{name}-{}", &digest[..8])
    }

    /// The port of each name of `ports` of `projects`, in the block of this
    /// worktree, which it claims when it has none.
    fn claimed(&self, projects: &[Project]) -> Result<Vec<Port>, ServiceError> {
        let named = ports::named(projects);
        if named.is_empty() {
            return Ok(Vec::new());
        }
        let blocks = claim::BLOCKS;
        let root = self.checkout.root.to_string_lossy();
        let folder = self.checkout.home.join("ports");
        let block = claim::claim(self.checkout.sys, &folder, blocks, &root, named.len())?
            .ok_or(ServiceError::Full)?;
        ports::assign(&named, blocks.ports(block))
    }
}

impl Ports for Local<'_> {
    fn ports<'a>(
        &'a self,
        projects: &'a [Project],
    ) -> BoxFuture<'a, Result<Vec<Port>, ExtensionError>> {
        Box::pin(async move { self.claimed(projects).map_err(answer) })
    }

    fn up<'a>(&'a self, project: &'a str) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move {
            let selected = self.select(Some(project), ".").map_err(answer)?;
            Local::up(self, &selected).await.map_err(answer)?;
            Ok(())
        })
    }

    fn down(&self) -> BoxFuture<'_, Result<(), ExtensionError>> {
        Box::pin(async move {
            Local::down(self).await.map_err(answer)?;
            Ok(())
        })
    }
}

/// `error` as the answer of [`Ports`].
fn answer(error: ServiceError) -> ExtensionError {
    match error {
        ServiceError::Extension(error) => error,
        other => ExtensionError::new(other.to_string()),
    }
}

/// The file of services of `project`, from the root, or `None`.
fn compose(project: &Project) -> Option<String> {
    let file = project.services.as_ref()?.compose.as_deref()?;
    Some(path::join(&project.path, file))
}

/// Each service of `statuses` by name, with its address. A port whose name
/// is the name of its project is where that project answers, so its address
/// is `http://`.
fn shown(mut statuses: Vec<ServiceStatus>, ports: &[Port]) -> Vec<Service> {
    statuses.sort_by(|left, right| left.service.cmp(&right.service));
    statuses
        .into_iter()
        .map(|status| Service {
            address: status.port.map(|port| {
                let app = ports
                    .iter()
                    .any(|named| named.port == port && named.name == named.project);
                if app {
                    format!("http://localhost:{port}")
                } else {
                    format!("localhost:{port}")
                }
            }),
            service: status.service,
            state: status.state,
        })
        .collect()
}
