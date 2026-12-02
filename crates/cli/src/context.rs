//! What every command receives: the flags, and the session of the workspace
//! that holds its folder.

use std::path::Path;
use std::sync::LazyLock;

use urepo_core::Error;
use urepo_core::config::Configuration;
use urepo_core::extension::ExtensionCatalog;
use urepo_core::graph::Graph;
use urepo_core::model::{DryRun, ExtensionName};
use urepo_core::run::{Confirmation, Scheduler};
use urepo_core::session::{Outside, Session};
use urepo_core::stack::Stacks;
use urepo_ext::Compose;
use urepo_sys::Sys;

use crate::exit::Exit;
use crate::flags::Flags;
use crate::view::{Report, View};

/// The names of the extensions compiled into `urepo`.
static BUILT_IN_NAMES: LazyLock<Vec<ExtensionName>> = LazyLock::new(urepo_ext::built_in_names);

/// The program that runs stacks.
static STACKS: LazyLock<Compose> = LazyLock::new(Compose::new);

/// The flags of one command and the session of the workspace that holds its folder, which
/// loads each stage the first time a command asks.
pub(crate) struct Context<'sys> {
    flags: Flags,
    session: Session<'sys>,
}

impl<'sys> Context<'sys> {
    /// A context that starts in the folder `-C` names, or in the current one.
    ///
    /// # Errors
    ///
    /// When the world cannot say which folder is current.
    pub(crate) fn new(sys: &'sys dyn Sys, flags: Flags) -> Result<Self, Error> {
        let folder = match &flags.folder {
            Some(folder) => sys.current_folder()?.join(folder),
            None => sys.current_folder()?,
        };
        let catalog = ExtensionCatalog {
            built_in_names: &BUILT_IN_NAMES,
            built_in: &urepo_ext::built_in,
            available: &urepo_ext::available,
        };
        let outside = Outside { stacks: &*STACKS };
        Ok(Self {
            flags,
            session: Session::open(sys, &folder, catalog, outside),
        })
    }

    /// The world.
    #[must_use]
    pub(crate) fn sys(&self) -> &'sys dyn Sys {
        self.session.sys()
    }

    /// The flags that work everywhere.
    #[must_use]
    pub(crate) const fn flags(&self) -> &Flags {
        &self.flags
    }

    /// Whether the command changes anything, as `--dry-run` says.
    #[must_use]
    pub(crate) fn dry_run(&self) -> DryRun {
        DryRun::from(self.flags.dry_run)
    }

    /// How actions that ask a person get an answer, as `--yes` says.
    #[must_use]
    pub(crate) const fn confirmation(&self) -> Confirmation {
        if self.flags.yes {
            Confirmation::Given
        } else {
            Confirmation::Ask
        }
    }

    /// The folder the command acts in: `-C`, or the current folder.
    #[must_use]
    pub(crate) fn folder(&self) -> &Path {
        self.session.folder()
    }

    /// The session of the workspace that holds the folder.
    #[must_use]
    pub(crate) const fn session(&self) -> &Session<'sys> {
        &self.session
    }

    /// The configuration of the workspace that holds the folder.
    ///
    /// # Errors
    ///
    /// When there is no workspace or a file is wrong or unreadable.
    pub(crate) fn configuration(&self) -> Result<&Configuration, Error> {
        self.session.configuration()
    }

    /// The graph of the workspace.
    ///
    /// # Errors
    ///
    /// When the configuration cannot be loaded, an enabled extension is not
    /// available, or project discovery and graph validation fail.
    pub(crate) async fn graph(&self) -> Result<&Graph, Error> {
        self.session.graph().await
    }

    /// The scheduler over the graph, the registry, the tools of this machine
    /// and the store of the workspace.
    ///
    /// # Errors
    ///
    /// When the graph cannot be resolved, the lock file has problems, or the
    /// store cannot be opened.
    pub(crate) async fn scheduler(&self) -> Result<Scheduler<'_>, Error> {
        self.session.scheduler().await
    }

    /// The stacks of the workspace's worktree.
    ///
    /// # Errors
    ///
    /// When the graph cannot be resolved, or the root file does not enable `compose`.
    pub(crate) async fn stacks(&self) -> Result<Stacks<'_>, Error> {
        self.session.stacks().await
    }

    /// The report of a command that ends with `view`: the view as JSON for
    /// `--json`, as text otherwise.
    ///
    /// # Errors
    ///
    /// When the view cannot be written as JSON.
    pub(crate) fn report(&self, view: &impl View) -> anyhow::Result<Report> {
        self.report_with_text(view, || view.text())
    }

    /// Like [`Context::report`], computing the text body with `text` only when
    /// text output is requested.
    ///
    /// # Errors
    ///
    /// When the view cannot be written as JSON.
    pub(crate) fn report_with_text(
        &self,
        view: &impl View,
        text: impl FnOnce() -> String,
    ) -> anyhow::Result<Report> {
        let exit = Exit::from(view.exit_status());
        if self.flags.json {
            return Ok(Report {
                body: serde_json::to_string_pretty(view)?,
                exit,
                silent: false,
            });
        }
        Ok(Report {
            body: text(),
            exit,
            silent: self.flags.quiet && exit == Exit::SUCCESS,
        })
    }
}
