//! The newest request of a release and its approvals, read from the release records and traced to
//! the runs that wrote them.
//!
//! Anyone with write access can create a deployment through GitHub's API, so a record counts only
//! when its run vouches for it: a record created by the workflow token, during a run of the
//! release workflow dispatched on the main branch by the account the record names, whose run name
//! asks for exactly what the record says.

use std::collections::BTreeMap;
use std::time::Duration;

use urepo_sys::Sys;

use crate::release::capabilities::github::{GitHub, ReleaseRecord, ReleaseRun};
use crate::release::release_error::ReleaseError;
use crate::release::requests::record::{Action, Record};
use crate::release::subject::Subject;

/// The account GitHub names as the creator of what a workflow's token writes.
pub const ACTIONS_ACCOUNT: &str = "github-actions[bot]";

/// The event of a run that a person dispatched.
const DISPATCH_EVENT: &str = "workflow_dispatch";

/// How long after its run last changed a record may still be written: a record written later
/// replays an old run.
const LATE_RECORD: Duration = Duration::from_secs(10 * 60);

/// The newest request of a release, with the accounts whose approvals of it hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Requested {
    /// The request.
    pub(crate) record: Record,
    /// The accounts that approved it, each once, in the order they did.
    pub(crate) approvals: Vec<String>,
}

/// The newest request for `subject` that its run vouches for, and the approvals of it that
/// theirs vouch for, or `None` when there is no such request. `main` is the main branch.
pub(crate) async fn newest(
    sys: &dyn Sys,
    github: &dyn GitHub,
    subject: &Subject<'_>,
    main: &str,
) -> Result<Option<Requested>, ReleaseError> {
    let mut records = github
        .release_records(sys, &subject.record_name(None))
        .await?;
    records.sort_by_key(|record| std::cmp::Reverse(record.id));
    let mut tracer = Tracer {
        sys,
        github,
        subject,
        main,
        runs: BTreeMap::new(),
    };
    let mut request = None;
    for (index, record) in records.iter().enumerate() {
        if let Some(traced) = tracer.trace(record, Action::Request).await? {
            request = Some((index, traced.clone()));
            break;
        }
    }
    let Some((index, record)) = request else {
        return Ok(None);
    };
    // An approval comes after the request it approves, so only later records can hold one.
    let mut approvals: Vec<String> = Vec::new();
    for later in records[..index].iter().rev() {
        let Some(approval) = tracer.trace(later, Action::Approve).await? else {
            continue;
        };
        let approves = approval.request == Some(record.run) && approval.commit == record.commit;
        let counted = approvals
            .iter()
            .any(|actor| actor.eq_ignore_ascii_case(&approval.actor));
        if approves && !counted {
            approvals.push(approval.actor.clone());
        }
    }
    Ok(Some(Requested { record, approvals }))
}

/// Traces records to their runs, asking GitHub for each run once.
struct Tracer<'call> {
    sys: &'call dyn Sys,
    github: &'call dyn GitHub,
    subject: &'call Subject<'call>,
    main: &'call str,
    runs: BTreeMap<u64, Option<ReleaseRun>>,
}

impl Tracer<'_> {
    /// The record's content when it is an `action` for the subject and its run vouches for it.
    async fn trace<'record>(
        &mut self,
        found: &'record ReleaseRecord,
        action: Action,
    ) -> Result<Option<&'record Record>, ReleaseError> {
        let Some(record) = &found.record else {
            return Ok(None);
        };
        if record.action != action
            || found.creator != ACTIONS_ACCOUNT
            || record.member != self.subject.project.name
            || record.environment != self.subject.environment.name
        {
            return Ok(None);
        }
        let run = match self.runs.get(&record.run) {
            Some(run) => run.clone(),
            None => {
                let run = self.github.release_run(self.sys, record.run).await?;
                self.runs.insert(record.run, run.clone());
                run
            }
        };
        let Some(run) = run else {
            return Ok(None);
        };
        Ok(vouches(&run, found, record, self.main).then_some(record))
    }
}

/// Whether `run` vouches for `record`, which `found` holds.
pub(crate) fn vouches(
    run: &ReleaseRun,
    found: &ReleaseRecord,
    record: &Record,
    main: &str,
) -> bool {
    let late = found
        .created
        .since_epoch()
        .saturating_sub(run.updated.since_epoch());
    let in_time = found.created >= run.created && (!run.completed || late <= LATE_RECORD);
    run.id == record.run
        && run.branch == main
        && run.event == DISPATCH_EVENT
        && run.actor.eq_ignore_ascii_case(&record.actor)
        && record.named_by(&run.name)
        && in_time
}
