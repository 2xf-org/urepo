//! What is live: the commit of an instance's most recent successful
//! deployment record.

use urepo_sys::{Sys, Timestamp};

use crate::model::Commit;
use crate::release::capabilities::github::{DeploymentRecord, DeploymentState, GitHub};
use crate::release::release_error::ReleaseError;

/// The commit live on one instance, and since when.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Live {
    /// The commit, or `None` when no release of the instance succeeded.
    pub(crate) commit: Option<Commit>,
    /// When its record was set to *success*.
    pub(crate) since: Option<Timestamp>,
    /// The state of the instance's most recent record, whatever it is.
    pub(crate) latest: Option<DeploymentState>,
}

impl Live {
    /// What `records` of one environment name say is live: the most
    /// recently created record whose state is *success*.
    pub(crate) fn from_records(records: &[DeploymentRecord]) -> Self {
        let success = newest_success(records);
        let latest = records.iter().max_by_key(|record| record.id);
        Self {
            commit: success.map(|record| record.commit.clone()),
            since: success.map(|record| record.updated),
            latest: latest.map(|record| record.state),
        }
    }

    /// Reads the records of the environment name `record_name` back from
    /// GitHub.
    pub(crate) async fn read(
        sys: &dyn Sys,
        github: &dyn GitHub,
        record_name: &str,
    ) -> Result<Self, ReleaseError> {
        let records = github.deployment_records(sys, record_name).await?;
        Ok(Self::from_records(&records))
    }
}

/// The commit that `records` of one environment name say is live: that of
/// the most recently created record whose state is *success*, whatever came
/// after it. `None` when no release succeeded.
#[must_use]
pub fn live_commit(records: &[DeploymentRecord]) -> Option<&Commit> {
    newest_success(records).map(|record| &record.commit)
}

fn newest_success(records: &[DeploymentRecord]) -> Option<&DeploymentRecord> {
    records
        .iter()
        .filter(|record| record.state == DeploymentState::Success)
        .max_by_key(|record| record.id)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::release::capabilities::github::DeploymentId;

    fn record(id: u64, commit: &str, state: DeploymentState) -> DeploymentRecord {
        DeploymentRecord {
            id: DeploymentId(id),
            environment: "prod:hub".to_owned(),
            commit: commit.parse().unwrap(),
            state,
            updated: Timestamp::from_unix(Duration::from_secs(id)),
        }
    }

    #[test]
    fn the_newest_success_is_live_whatever_came_after_it() {
        let records = [
            record(1, "aaaa", DeploymentState::Success),
            record(3, "cccc", DeploymentState::Failure),
            record(2, "bbbb", DeploymentState::Success),
            record(4, "dddd", DeploymentState::InProgress),
        ];
        let live = Live::from_records(&records);
        assert_eq!(live.commit, Some("bbbb".parse().unwrap()));
        assert_eq!(live_commit(&records), live.commit.as_ref());
        assert_eq!(
            live.since,
            Some(Timestamp::from_unix(Duration::from_secs(2)))
        );
    }

    #[test]
    fn nothing_is_live_without_a_success() {
        let records = [record(1, "aaaa", DeploymentState::Failure)];
        let live = Live::from_records(&records);
        assert_eq!(live.commit, None);
        assert_eq!(live.latest, Some(DeploymentState::Failure));
    }
}
