//! The text of the views of releases: past releases, status, plan, request
//! and apply.

use std::fmt::Write as _;

use urepo_core::model::DryRun;
use urepo_core::release::{
    CiApplyListView, CiApplyView, GateReport, PlanOutput, ReleaseListView, ReleaseOutcome,
    ReleasePlanView, ReleaseRequestView, ReleaseStatusView, TasksOutcome,
};

use crate::table::{self, Table};
use crate::view::View;

impl View for ReleaseListView {
    fn text(&self) -> String {
        if self.releases.is_empty() {
            return format!("no releases of {}@{}", self.project, self.environment);
        }
        let mut table = Table::new(["id", "commit", "released", "state"]);
        for release in &self.releases {
            table.push([
                release.id.to_string(),
                release.commit.to_string(),
                release.created.to_string(),
                release
                    .state
                    .map_or_else(String::new, |state| state.to_string()),
            ]);
        }
        table.render()
    }
}

/// A commit, or `none` when there is not one.
fn commit(commit: Option<&impl ToString>) -> String {
    commit.map_or_else(|| "none".to_owned(), ToString::to_string)
}

impl View for ReleaseStatusView {
    fn text(&self) -> String {
        let mut table = Table::new([
            "project",
            "environment",
            "live",
            "behind",
            "desired",
            "requested by",
            "held by",
        ]);
        for row in &self.rows {
            table.push([
                row.project.to_string(),
                row.environment.to_string(),
                commit(row.live.as_ref()),
                row.behind_text(),
                commit(row.desired.as_ref()),
                row.requested_by.clone().unwrap_or_default(),
                row.held_by
                    .as_ref()
                    .map_or_else(String::new, ToString::to_string),
            ]);
        }
        table.render()
    }
}

/// The release, what is live, the steps, the gates and the commits.
impl View for ReleasePlanView {
    fn text(&self) -> String {
        let mut sections = vec![format!(
            "release {}@{} at {}\nlive    {}",
            self.project,
            self.environment,
            self.target,
            commit(self.live.as_ref())
        )];
        match &self.steps {
            None if self.live.as_ref() == Some(&self.target) => {
                sections.push("the target is live already".to_owned());
            }
            None => {}
            Some(PlanOutput::Text(output)) => {
                sections.push(format!("steps\n{}", indented(output.trim_end())));
            }
            Some(PlanOutput::Steps(steps)) => {
                let items: Vec<String> = steps
                    .iter()
                    .map(|step| {
                        format!(
                            "{} {} {} (undo: {})",
                            step.on, step.action, step.what, step.undo
                        )
                    })
                    .collect();
                sections.push(format!("steps\n{}", indented(&items.join("\n"))));
            }
        }
        sections.push(gates(&self.gates));
        if !self.commits.is_empty() {
            let commits: Vec<String> = self.commits.iter().map(ToString::to_string).collect();
            sections.push(format!("commits\n{}", indented(&commits.join("\n"))));
        }
        sections.join("\n\n")
    }
}

impl View for ReleaseRequestView {
    fn text(&self) -> String {
        let verb = if self.dry_run == DryRun::On {
            "would request"
        } else {
            "requested"
        };
        let mut text = format!("{verb} {}", self.request.scope);
        match &self.request.commit {
            Some(commit) => {
                let _ = write!(text, " at {commit}");
            }
            None => text.push_str(" at the commit live in the preceding environment"),
        }
        if let Some(waiver) = &self.request.waiver {
            let _ = write!(
                text,
                "\nwaiving  {}\nreason   {}",
                waiver.gate, waiver.reason
            );
        }
        let _ = write!(text, "\nname     {}", self.name);
        text
    }
}

impl View for CiApplyListView {
    fn text(&self) -> String {
        let mut sections = Vec::new();
        if self.releases.is_empty() {
            sections.push("no release to apply".to_owned());
        } else {
            let mut table = Table::new(["release", "runner"]);
            for release in &self.releases {
                table.push([release.id.clone(), release.runner.clone()]);
            }
            sections.push(table.render());
        }
        if !self.held.is_empty() {
            let mut table = Table::new(["held release", "desired", "held by", "reason"]);
            for held in &self.held {
                table.push([
                    format!("{}@{}", held.project, held.environment),
                    held.desired.to_string(),
                    held.held_by.to_string(),
                    held.held_by.reason(),
                ]);
            }
            sections.push(table.render());
        }
        if let Some(path) = &self.github_output {
            sections.push(format!("wrote the matrix to {}", path.display()));
        }
        if let Some(path) = &self.step_summary {
            sections.push(format!("wrote the releases to {}", path.display()));
        }
        for refusal in &self.refused {
            sections.push(format!("error: {refusal}"));
        }
        sections.join("\n\n")
    }
}

impl View for CiApplyView {
    fn text(&self) -> String {
        let report = &self.release;
        let mut rows = vec![
            (
                "release",
                format!("{}@{}", report.project, report.environment),
            ),
            ("live", commit(report.live.as_ref())),
            ("desired", commit(report.desired.as_ref())),
        ];
        if let Some(actor) = &report.requested_by {
            rows.push(("requested by", actor.clone()));
        }
        rows.push(("outcome", report.outcome.to_string()));
        if let Some(reason) = &report.reason {
            rows.push(("reason", reason.clone()));
        }
        let mut sections = vec![table::fields(rows)];
        if !report.gates.is_empty() {
            sections.push(gates(&report.gates));
        }
        match &report.prepare {
            Some(TasksOutcome::Failed { output }) => {
                sections.push(format!("prepare  failed\n{}", indented(output)));
            }
            Some(outcome) => sections.push(format!("prepare  {outcome}")),
            None => {}
        }
        if let Some(output) = &report.output {
            sections.push(format!("apply  failed\n{}", indented(output)));
        }
        if self.dry_run == DryRun::On && report.outcome == ReleaseOutcome::WouldApply {
            sections.insert(0, "dry run: nothing was changed".to_owned());
        }
        sections.join("\n\n")
    }
}

/// Each gate with its state and reason.
fn gates(gates: &[GateReport]) -> String {
    let mut table = Table::new(["gate", "state", "reason"]);
    for gate in gates {
        table.push([
            gate.gate.to_string(),
            gate.state.to_string(),
            gate.reason.clone(),
        ]);
    }
    table.render()
}

/// `text` with each line indented, as a failure's output is under its report.
fn indented(text: &str) -> String {
    text.lines()
        .map(|line| format!("  {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use urepo_core::model::Gate;
    use urepo_core::release::{GateState, Hold, PastRelease, ReleaseState, ReleaseStatusRow};
    use urepo_core::{ExitStatus, Exits};

    use super::*;

    fn plan() -> ReleasePlanView {
        ReleasePlanView {
            v: 1,
            project: "api".parse().expect("a project"),
            environment: "prod".parse().expect("an environment"),
            target: "9f2b7c10".parse().expect("a commit"),
            live: Some("7c1e0d4a".parse().expect("a commit")),
            steps: Some(PlanOutput::Text("deploy api\n".to_owned())),
            commits: vec!["5d3a9e21".parse().expect("a commit")],
            gates: vec![GateReport {
                gate: Gate::After,
                state: GateState::Held,
                reason: "9f2b7c10 was never live in qa".to_owned(),
            }],
            held: true,
        }
    }

    #[test]
    fn a_plan_reads_from_what_is_live_to_the_commits() {
        let text = plan().text();
        let position = |needle: &str| {
            text.find(needle)
                .unwrap_or_else(|| panic!("{needle} in {text}"))
        };
        let order = [
            "release api@prod at 9f2b7c10",
            "live    7c1e0d4a",
            "steps\n  deploy api",
            "after  holds",
            "commits\n  5d3a9e21",
        ];
        let positions: Vec<usize> = order.iter().map(|needle| position(needle)).collect();
        assert!(positions.is_sorted(), "{text}");
    }

    #[test]
    fn a_held_plan_exits_3() {
        assert_eq!(plan().exit_status(), ExitStatus::Held);
    }

    #[test]
    fn a_status_row_names_who_asked_and_what_holds_it() {
        let view = ReleaseStatusView {
            v: 1,
            rows: vec![ReleaseStatusRow {
                project: "portal".parse().expect("a project"),
                environment: "prod".parse().expect("an environment"),
                live: Some("7c1e0d4a".parse().expect("a commit")),
                behind: Some(2),
                changed: vec!["shared".parse().expect("a project")],
                reason: None,
                desired: Some("9f2b7c10".parse().expect("a commit")),
                requested_by: Some("mara".to_owned()),
                held_by: Some(Hold::Gate(GateReport {
                    gate: Gate::After,
                    state: GateState::Held,
                    reason: "9f2b7c10 was never live in qa".to_owned(),
                })),
            }],
        };
        let text = view.text();
        assert!(text.contains("mara") && text.contains("after"), "{text}");
        assert!(text.contains("2 (shared)"), "{text}");
    }

    /// A shared package released with `hub` and not with `web` leaves `web`
    /// behind, and the row names the package.
    #[test]
    fn the_status_table_shows_how_far_each_release_is_behind() {
        let row = |project: &str, environment: &str, live: &str, behind: usize| ReleaseStatusRow {
            project: project.parse().expect("a project"),
            environment: environment.parse().expect("an environment"),
            live: Some(live.parse().expect("a commit")),
            behind: Some(behind),
            changed: Vec::new(),
            desired: Some(live.parse().expect("a commit")),
            requested_by: None,
            held_by: None,
            reason: None,
        };
        let mut web = row("web", "qa", "7c1e0d4a9b1f", 1);
        web.changed = vec!["packages/shared".parse().expect("a project")];
        web.requested_by = Some("mara".to_owned());
        let mut hub = row("hub", "qa", "9f2b7c10d3e4", 0);
        hub.requested_by = Some("mara".to_owned());
        let view = ReleaseStatusView {
            v: 1,
            rows: vec![
                row("hub", "dev", "9f2b7c10d3e4", 0),
                hub,
                row("web", "dev", "9f2b7c10d3e4", 0),
                web,
            ],
        };
        assert_eq!(
            view.text(),
            "project  environment  live          behind               desired       requested by\n\
             hub      dev          9f2b7c10d3e4  0                    9f2b7c10d3e4\n\
             hub      qa           9f2b7c10d3e4  0                    9f2b7c10d3e4  mara\n\
             web      dev          9f2b7c10d3e4  0                    9f2b7c10d3e4\n\
             web      qa           7c1e0d4a9b1f  1 (packages/shared)  7c1e0d4a9b1f  mara"
        );
    }

    #[test]
    fn a_failed_attempt_shows_in_the_status_and_the_list() {
        let attempt = PastRelease {
            id: 1004,
            commit: "9f2b7c10".parse().expect("a commit"),
            created: "2026-11-30T12:00:00Z".parse().expect("a time"),
            state: Some(ReleaseState::Failure),
            request: Some(4182),
        };
        let status = ReleaseStatusView {
            v: 1,
            rows: vec![ReleaseStatusRow {
                project: "portal".parse().expect("a project"),
                environment: "prod".parse().expect("an environment"),
                live: None,
                behind: None,
                changed: Vec::new(),
                reason: None,
                desired: Some(attempt.commit.clone()),
                requested_by: Some("mara".to_owned()),
                held_by: Some(Hold::FailedAttempt(attempt.clone())),
            }],
        };
        let text = status.text();
        assert!(text.contains("failed attempt"), "{text}");
        let list = ReleaseListView {
            v: 1,
            project: "portal".parse().expect("a project"),
            environment: "prod".parse().expect("an environment"),
            releases: vec![attempt],
        };
        let text = list.text();
        assert!(text.contains("failure"), "{text}");
    }
}
