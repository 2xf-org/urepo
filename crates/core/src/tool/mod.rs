//! Tools: the programs at exact versions that `[tools]` pins, as
//! [`urepo_api::Tools`].
//!
//! - `known/` holds the eight tools that urepo knows, as data files, and
//!   [`known`] adds each `[tool.<name>]` of the file.
//! - [`lock`] keeps `urepo.lock`, with the address and the checksum of each
//!   archive. A new pin updates it on a laptop, and fails in CI.
//! - [`installed`] installs an archive into `~/.urepo/tools` the first time
//!   that something needs it.
//! - [`entries`] keeps `~/.urepo/bin`, and [`name`] says what a name of it
//!   runs. [`urepo`] gives the urepo that the file pins.
//!
//! A task gets the folders of the pinned tools that it reads first on its
//! `PATH`. Its key holds the version of each, and the installed folder of
//! its archive, so a new version or a new archive runs it again.

mod archive;
pub mod entries;
mod error;
pub mod installed;
pub mod known;
pub mod lock;
pub mod name;
pub mod urepo;
mod vendor;

use std::path::Path;

use futures::lock::Mutex;
use urepo_api::{Config, ExtensionError, Job, Pinned, Programs, Project, Task, Tool, Tools};
use urepo_sys::Sys;

use crate::checkout::Checkout;

pub use error::ToolError;
pub use lock::Lock;

/// The pinned tools of a repository, as its tasks get them. It updates the
/// lock and installs the tools that a task reads the first time that a task
/// asks.
pub struct Shell<'shell> {
    checkout: Checkout<'shell>,
    /// The lock, once the first task asked. It is held while a tool
    /// installs, so that tasks that start together download each tool once.
    lock: Mutex<Option<Result<Lock, ToolError>>>,
}

/// The tools of `checkout`.
#[must_use]
pub fn open<'checkout>(checkout: &Checkout<'checkout>) -> Shell<'checkout> {
    Shell {
        checkout: *checkout,
        lock: Mutex::new(None),
    }
}

/// Whether urepo runs in a job of the forge, where it never writes the lock.
fn in_ci(checkout: &Checkout<'_>) -> bool {
    matches!(checkout.extensions.forge.job(checkout.sys), Job::Ci { .. })
}

/// The pins of `project`: `[tools]`, with the pins of the project in place of
/// those of the same name, sorted by name.
fn pins_of(config: &Config, project: &Project) -> Vec<Tool> {
    let mut pins: Vec<Tool> = config
        .tools
        .iter()
        .filter(|pin| project.tools.iter().all(|own| own.name != pin.name))
        .chain(&project.tools)
        .cloned()
        .collect();
    pins.sort();
    pins
}

/// Makes the entries of `~/.urepo/bin` for each program of the known tools,
/// of each `[tool.<name>]` of `config`, and of each installed tool of `lock`.
///
/// # Errors
///
/// When the machine refuses a call.
pub fn refresh_entries(
    sys: &dyn Sys,
    home: &Path,
    config: Option<&Config>,
    lock: Option<&Lock>,
) -> Result<(), ToolError> {
    let mut names = known::program_names(config);
    if let (Some(config), Some(lock)) = (config, lock) {
        let platform = sys.platform().to_string();
        for locked in lock
            .archives
            .iter()
            .filter(|locked| locked.platform == platform)
        {
            if installed::is_installed(sys, home, locked)? {
                let bin = installed::bin(sys, config, home, locked)?;
                names.extend(installed::programs_in(sys, &bin));
            }
        }
    }
    names.sort();
    names.dedup();
    entries::refresh(sys, home, &names)
}

/// One pinned tool of `urepo install`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledTool {
    /// The pin.
    pub tool: Tool,
    /// Whether it was installed now, and not before.
    pub now: bool,
}

/// What `urepo install` did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Install {
    /// Each pin of the repository, sorted by name and version.
    pub tools: Vec<InstalledTool>,
    /// Whether `urepo.lock` was written.
    pub lock_written: bool,
}

/// Updates the lock of `checkout`, installs each of its pins on this
/// machine, and makes the entries of `~/.urepo/bin`.
///
/// # Errors
///
/// [`ToolError::Behind`] in CI when the lock is behind, and the errors of
/// the downloads.
pub async fn install(checkout: &Checkout<'_>) -> Result<Install, ToolError> {
    let sys = checkout.sys;
    let (lock, lock_written) =
        lock::update(sys, checkout.root, checkout.config, in_ci(checkout)).await?;
    let platform = sys.platform();
    let mut tools = Vec::new();
    for pin in lock::pins(checkout.config) {
        let locked = lock
            .archive(&pin.name, &pin.version, platform)
            .ok_or_else(|| ToolError::NoBuild {
                tool: pin.name.clone(),
                version: pin.version.clone(),
                platform: platform.to_string(),
            })?;
        let now = installed::install(sys, checkout.home, locked).await?;
        tools.push(InstalledTool { tool: pin, now });
    }
    refresh_entries(sys, checkout.home, Some(checkout.config), Some(&lock))?;
    Ok(Install {
        tools,
        lock_written,
    })
}

impl Shell<'_> {
    /// The programs of `task` of `project`, with the lock held.
    async fn programs_of(&self, project: &Project, task: &Task) -> Result<Programs, ToolError> {
        let Checkout {
            sys, config, home, ..
        } = self.checkout;
        let shell = sys.variable("PATH").unwrap_or_default();
        let pins: Vec<Tool> = pins_of(config, project)
            .into_iter()
            .filter(|pin| task.tools.contains(&pin.name))
            .filter(|pin| known::source(config, &pin.name).is_ok())
            .collect();
        if pins.is_empty() {
            return Ok(Programs {
                path: Vec::new(),
                pinned: Vec::new(),
                shell,
            });
        }
        let mut guard = self.lock.lock().await;
        let state = match &mut *guard {
            Some(state) => state,
            empty @ None => {
                let updated = lock::update(sys, self.checkout.root, config, in_ci(&self.checkout))
                    .await
                    .map(|(lock, _)| lock);
                if let Ok(lock) = &updated {
                    refresh_entries(sys, home, Some(config), Some(lock))?;
                }
                empty.insert(updated)
            }
        };
        let lock = state.as_ref().map_err(Clone::clone)?;
        let platform = sys.platform();
        let mut path = Vec::new();
        let mut pinned = Vec::new();
        for pin in pins {
            let locked = lock
                .archive(&pin.name, &pin.version, platform)
                .ok_or_else(|| ToolError::NoBuild {
                    tool: pin.name.clone(),
                    version: pin.version.clone(),
                    platform: platform.to_string(),
                })?;
            installed::install(sys, home, locked).await?;
            path.extend(installed::bin(sys, config, home, locked)?);
            pinned.push(Pinned {
                name: pin.name,
                version: pin.version,
                program: installed::folder(home, locked)
                    .to_string_lossy()
                    .into_owned(),
            });
        }
        Ok(Programs {
            path,
            pinned,
            shell,
        })
    }
}

impl Shell<'_> {
    /// The programs that `task` of `project` would get, from the lock as it
    /// is: no tool is installed, and no file is written. A pin that the lock
    /// does not have stands as `none`, so the task would run.
    fn planned_of(&self, project: &Project, task: &Task) -> Result<Programs, ToolError> {
        let Checkout {
            sys, config, home, ..
        } = self.checkout;
        let lock = Lock::read(sys, self.checkout.root)?;
        let platform = sys.platform();
        let mut path = Vec::new();
        let mut pinned = Vec::new();
        for pin in pins_of(config, project)
            .into_iter()
            .filter(|pin| task.tools.contains(&pin.name))
            .filter(|pin| known::source(config, &pin.name).is_ok())
        {
            let program = match lock.archive(&pin.name, &pin.version, platform) {
                Some(locked) => {
                    if installed::is_installed(sys, home, locked)? {
                        path.extend(installed::bin(sys, config, home, locked)?);
                    }
                    installed::folder(home, locked)
                        .to_string_lossy()
                        .into_owned()
                }
                None => "none".to_owned(),
            };
            pinned.push(Pinned {
                name: pin.name,
                version: pin.version,
                program,
            });
        }
        Ok(Programs {
            path,
            pinned,
            shell: sys.variable("PATH").unwrap_or_default(),
        })
    }
}

impl Tools for Shell<'_> {
    fn planned<'a>(
        &'a self,
        project: &'a Project,
        task: &'a Task,
    ) -> urepo_sys::BoxFuture<'a, Result<Programs, ExtensionError>> {
        Box::pin(async move { Ok(self.planned_of(project, task)?) })
    }

    fn programs<'a>(
        &'a self,
        project: &'a Project,
        task: &'a Task,
    ) -> urepo_sys::BoxFuture<'a, Result<Programs, ExtensionError>> {
        Box::pin(async move { Ok(self.programs_of(project, task).await?) })
    }
}
