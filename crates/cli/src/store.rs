//! The `store` group: what the local store holds and the remote it reads.

use clap::{Args, Subcommand};
use urepo_core::model::DryRun;
use urepo_core::store::{
    CleanScope, DroppedKind, LocalStore, Remote, StoreCleanView, StoreStatusView,
};

use crate::context::Context;
use crate::flags::DryRunFlag;
use crate::names;
use crate::table::{self, Table};
use crate::view::{Report, View};

/// The arguments of `urepo store`.
#[derive(Args, Debug)]
pub(crate) struct Arguments {
    #[command(subcommand)]
    action: Action,
}

/// The commands of the `store` group.
#[derive(Debug, Subcommand)]
enum Action {
    /// Print the size of the local store and the remote it reads.
    Status,
    /// Drop local entries, the least recently used first, down to the `keep` of `[store]`.
    Clean {
        /// Drop every entry, whatever `keep` says.
        #[arg(long)]
        all: bool,
        #[command(flatten)]
        dry_run: DryRunFlag,
    },
}

/// Runs the action of `arguments` and reports its view.
pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report> {
    let sys = context.sys();
    let settings = context.configuration()?.workspace().store;
    match arguments.action {
        Action::Status => {
            let view = context.session().store()?.status(settings.keep).await?;
            context.report(&view)
        }
        Action::Clean { all, dry_run } => {
            let scope = if all {
                CleanScope::All
            } else {
                CleanScope::DownToKeep
            };
            let store = LocalStore::open(sys)?;
            let view = store.clean(settings.keep, scope, dry_run.get())?;
            context.report(&view)
        }
    }
}

impl View for StoreStatusView {
    fn text(&self) -> String {
        let local = &self.local;
        let mut text = table::fields([
            ("local", local.folder.display().to_string()),
            (
                "size",
                format!(
                    "{} of {} kept",
                    local.bytes.approximate(),
                    local.keep.approximate()
                ),
            ),
            ("records", local.records.to_string()),
            ("failures", local.failures.to_string()),
            ("blobs", local.blobs.to_string()),
        ]);
        match &self.remote {
            None => text.push_str("\n\nremote  none"),
            Some(remote) if remote.turned_off => {
                text.push_str("\n\n");
                text.push_str(&table::fields([
                    ("remote", remote.address.clone()),
                    ("status", format!("turned off by {}=off", Remote::VARIABLE)),
                ]));
            }
            Some(remote) => {
                let answer = match (&remote.problem, remote.answered) {
                    (Some(problem), _) => format!("did not answer: {problem}"),
                    (None, true) => "answered".to_owned(),
                    (None, false) => "did not answer".to_owned(),
                };
                text.push_str("\n\n");
                text.push_str(&table::fields([
                    ("remote", remote.address.clone()),
                    ("reads", remote.read.join(", ")),
                    (
                        "writes",
                        remote.write.clone().unwrap_or_else(|| "nothing".to_owned()),
                    ),
                    ("status", answer),
                ]));
            }
        }
        text
    }
}

impl View for StoreCleanView {
    fn text(&self) -> String {
        let sizes = format!(
            "{} -> {} (keep {})",
            self.bytes_before.approximate(),
            self.bytes_after.approximate(),
            self.keep.approximate(),
        );
        if self.dropped.is_empty() && self.blobs == 0 {
            let nothing = match self.dry_run {
                DryRun::Off => "nothing to drop",
                DryRun::On => "nothing would be dropped",
            };
            return format!("{sizes}\n{nothing}");
        }
        let (verb, blobs) = match self.dry_run {
            DryRun::Off => ("dropped", "blobs removed"),
            DryRun::On => ("would drop", "blobs would be removed"),
        };
        let mut text = format!(
            "{sizes}\n{verb} {} entries, {} {blobs}",
            self.dropped.len(),
            self.blobs,
        );
        if !self.dropped.is_empty() {
            let mut table = Table::new(["task", "kind", "size", "key"]);
            for entry in &self.dropped {
                let kind = match entry.kind {
                    DroppedKind::Record => "record",
                    DroppedKind::Failure => "failure",
                };
                table.push([
                    entry.task.to_string(),
                    kind.to_owned(),
                    entry.bytes.approximate(),
                    names::short_hash(&entry.key),
                ]);
            }
            text.push_str("\n\n");
            text.push_str(&table.render());
        }
        text
    }
}
