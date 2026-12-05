//! `--watch`: wait until a file of the checkout changes.

use std::time::Duration;

use futures::future::{self, Either};

use crate::hash;
use crate::task::run::error::TaskError;
use crate::task::run::runner::Runner;

/// What a watch sees of a file: its size, its executable bit, and its time.
type Seen = (u64, bool, Duration);

/// How often a watch looks at the files.
const LOOK: Duration = Duration::from_millis(500);

impl Runner<'_> {
    /// Waits until a file of the checkout is added, removed, or changed: its
    /// size, its time, or its executable bit.
    ///
    /// # Errors
    ///
    /// When the files cannot be listed, and when a signal stopped the wait.
    pub async fn wait_for_change(&self) -> Result<(), TaskError> {
        let look = Box::pin(async {
            let before = self.look().await?;
            loop {
                self.sys().sleep(LOOK).await;
                if self.look().await? != before {
                    return Ok(());
                }
            }
        });
        match future::select(look, Box::pin(self.sys().signal())).await {
            Either::Left((changed, _)) => changed,
            Either::Right((signal, _)) => Err(TaskError::Stopped(signal)),
        }
    }

    /// What stands for the files of the checkout now.
    async fn look(&self) -> Result<String, TaskError> {
        let files = self.history().files().await?;
        let seen: Vec<(String, Option<Seen>)> = files
            .into_iter()
            .map(|file| {
                let metadata = self.sys().metadata(&self.root().join(&file)).ok().flatten();
                let seen = metadata.map(|metadata| {
                    (
                        metadata.size,
                        metadata.executable,
                        metadata.modified.since_epoch(),
                    )
                });
                (file, seen)
            })
            .collect();
        Ok(hash::json(&seen))
    }
}
