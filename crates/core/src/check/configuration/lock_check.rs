//! The checks of the tools and the lock against the catalog.

use std::collections::BTreeSet;

use urepo_sys::Platform;

use crate::check::check::{Check, CheckName, Findings};
use crate::config::Configuration;
use crate::model::{Project, ToolName, Version, Workspace};
use crate::tool::Catalog;

/// The tools and the lock of a workspace, checked together.
pub(crate) struct LockCheck<'call> {
    /// The configuration, whose lock file is read.
    pub(crate) configuration: &'call Configuration,
    /// The workspace, with its pinned `urepo` and its root tools.
    pub(crate) workspace: &'call Workspace,
    /// Every project; empty when the graph did not resolve, which leaves the
    /// root's tools.
    pub(crate) projects: &'call [&'call Project],
    /// The platform `urepo` runs on.
    pub(crate) platform: Platform,
    /// The version of the `urepo` that runs.
    pub(crate) running: &'call Version,
    /// Whether the `urepo` script, which reads the pin, is at the root.
    pub(crate) script: UrepoScript,
}

/// Whether the workspace root holds the `urepo` script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UrepoScript {
    /// It does, so the lock must pin `urepo` for it to read.
    Present,
    /// It does not, and nothing reads the pin.
    Absent,
}

impl LockCheck<'_> {
    /// The check of the tools and the check of the lock.
    pub(crate) fn run(&self) -> [Check; 2] {
        let catalog = &Catalog::with_local(&self.configuration.tools);
        let wanted = self.wanted();
        let mut tools = Findings::default();
        let mut lock = Findings::default();
        self.tools(catalog, &wanted, &mut tools);
        self.archives(catalog, &wanted, &mut lock);
        self.urepo(&mut lock);
        [
            tools.into_check(CheckName::Tools),
            lock.into_check(CheckName::Lock),
        ]
    }

    /// Every tool and version that any project resolves, or the root's when
    /// there are no projects.
    fn wanted(&self) -> BTreeSet<(ToolName, Version)> {
        let mut wanted: BTreeSet<(ToolName, Version)> = self
            .projects
            .iter()
            .flat_map(|project| self.workspace.tools_of(project))
            .collect();
        wanted.extend(self.workspace.tools.clone());
        wanted
    }

    fn tools(
        &self,
        catalog: &Catalog,
        wanted: &BTreeSet<(ToolName, Version)>,
        findings: &mut Findings,
    ) {
        for (tool, version) in wanted {
            if let Err(error) = catalog.source(tool, version, self.platform) {
                findings.problem(format!("{tool} {version} on {}: {error}", self.platform));
            }
        }
    }

    fn archives(
        &self,
        catalog: &Catalog,
        wanted: &BTreeSet<(ToolName, Version)>,
        findings: &mut Findings,
    ) {
        for archive in &self.configuration.lock.archives {
            let key = (archive.tool.clone(), archive.version.clone());
            if !wanted.contains(&key) {
                findings.problem(format!(
                    "{} {} on {} is in .urepo/urepo.lock and no project resolves it; it is stale, and `urepo tool lock` drops it",
                    archive.tool, archive.version, archive.platform
                ));
                continue;
            }
            match catalog.source(&archive.tool, &archive.version, archive.platform) {
                Ok(source) if source.url == archive.url => {}
                Ok(source) => findings.problem(format!(
                    "{} {} on {}: .urepo/urepo.lock addresses {} and the catalog addresses {}",
                    archive.tool, archive.version, archive.platform, archive.url, source.url
                )),
                Err(error) => findings.problem(format!(
                    "{} {} on {}: .urepo/urepo.lock holds an archive the catalog cannot address ({error})",
                    archive.tool, archive.version, archive.platform
                )),
            }
        }
        for (tool, version) in wanted {
            if catalog.source(tool, version, self.platform).is_ok()
                && self
                    .configuration
                    .lock
                    .archive(tool, version, self.platform)
                    .is_none()
            {
                findings.problem(format!(
                    "{tool} {version} is not in .urepo/urepo.lock for {}; run `urepo tool install`",
                    self.platform
                ));
            }
        }
    }

    /// The lock pins the `urepo` the root file names, with a checksum for this
    /// platform, and the running `urepo` is that version. Only the `urepo` script
    /// reads the pin, so without it a missing or wrong pin is a note.
    fn urepo(&self, findings: &mut Findings) {
        let pinned = &self.workspace.urepo;
        let mut wrong = Vec::new();
        match &self.configuration.lock.urepo {
            None => wrong.push(format!(".urepo/urepo.lock does not pin urepo {pinned}")),
            Some(locked) => {
                if locked.version != *pinned {
                    wrong.push(format!(
                        ".urepo/urepo.lock pins urepo {} and .urepo/urepo.toml names {pinned}",
                        locked.version
                    ));
                }
                if !locked
                    .checksums
                    .iter()
                    .any(|entry| entry.platform == self.platform)
                {
                    wrong.push(format!(
                        ".urepo/urepo.lock has no checksum of urepo {} for {}",
                        locked.version, self.platform
                    ));
                }
            }
        }
        for sentence in wrong {
            match self.script {
                UrepoScript::Present => findings.problem(format!(
                    "{sentence}, and the `urepo` script reads the pin; run `urepo tool install`"
                )),
                UrepoScript::Absent => findings.note(format!(
                    "{sentence}; nothing reads the pin, since the workspace root has no `urepo` script"
                )),
            }
        }
        if self.running != pinned {
            findings.problem(format!(
                "this urepo is {} and .urepo/urepo.toml pins {pinned}; run urepo through the `urepo` script at the root of the workspace, which downloads the pinned version",
                self.running
            ));
        }
    }
}
