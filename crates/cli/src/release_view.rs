//! The text of the views of releases: past releases, status, plan, request
//! and apply.

use std::fmt::Write as _;

use urepo_core::model::DryRun;
use urepo_core::release::{
    CiApplyListView, CiApplyView, CiRequestView, Disagreement, GateReport, InstanceOutcome,
    PlanFormat, ReleaseListView, ReleasePlanView, ReleaseReport, ReleaseRequestView,
    ReleaseStatusView, TasksOutcome,
};

use crate::names;
use crate::table::{self, Table};
use crate::view::View;

impl View for ReleaseListView {
    fn text(&self) -> String {
        if self.releases.is_empty() {
            return format!("no releases of {}@{}", self.project, self.environment);
        }
        let mut table = Table::new(["id", "instance", "commit", "state", "updated"]);
        for release in &self.releases {
            table.push([
                release.id.to_string(),
                instance(release.instance.as_ref()),
                release.commit.to_string(),
                release.state.to_string(),
                release.updated.to_string(),
            ]);
        }
        table.render()
    }
}

/// An instance's name, or nothing for the unnamed one.
fn instance(name: Option<&impl ToString>) -> String {
    name.map(ToString::to_string).unwrap_or_default()
}

/// A commit, or `none` when there is not one.
fn commit(commit: Option<&impl ToString>) -> String {
    commit.map_or_else(|| "none".to_owned(), ToString::to_string)
}

/// One line for each instance, except that a group whose instances all
/// agree is one line with their count; `--json` keeps every instance.
impl View for ReleaseStatusView {
    fn text(&self) -> String {
        let mut table = Table::new([
            "project",
            "environment",
            "instance",
            "live",
            "desired",
            "held by",
        ]);
        for group in &self.groups {
            let rows = &self.rows[group.first..group.first + group.instances];
            let shown = if group.uniform && group.instances > 1 {
                &rows[..1]
            } else {
                rows
            };
            for row in shown {
                let name = if shown.len() < rows.len() {
                    format!("{} instances", group.instances)
                } else {
                    instance(row.instance.as_ref())
                };
                table.push([
                    row.project.to_string(),
                    row.environment.to_string(),
                    name,
                    commit(row.live.as_ref()),
                    commit(row.desired.as_ref()),
                    row.held_by
                        .as_ref()
                        .map_or_else(String::new, |gate| gate.gate.to_string()),
                ]);
            }
        }
        let mut sections = vec![table.render()];
        sections.extend(self.disagreements.iter().map(disagreement));
        sections.join("\n\n")
    }
}

/// The sentence that says two projects are live on different contract hashes.
fn disagreement(found: &Disagreement) -> String {
    let place = match &found.instance {
        Some(instance) => format!("{} instance {instance}", found.environment),
        None => found.environment.to_string(),
    };
    let sides: Vec<String> = found
        .projects
        .iter()
        .map(|side| {
            format!(
                "{} is live on {} with {}",
                side.project,
                side.live,
                names::short_hash(&side.hash)
            )
        })
        .collect();
    format!(
        "the contract {} disagrees in {place}: {}; {}",
        found.contract,
        sides.join(", "),
        found.reason
    )
}

impl View for ReleasePlanView {
    fn text(&self) -> String {
        plan_text(self)
    }
}

/// A plan as the terminal shows it, in the order [`ReleasePlanView::write`] walks.
fn plan_text(plan: &ReleasePlanView) -> String {
    let mut text = PlanText::default();
    plan.write(&mut text);
    text.blocks.join("\n\n")
}

/// The terminal's surface for a plan: blocks separated by a blank line, a
/// section's title on a line above its first block.
#[derive(Default)]
struct PlanText {
    blocks: Vec<String>,
    title: Option<String>,
}

impl PlanText {
    fn push(&mut self, block: String) {
        match self.title.take() {
            Some(title) => self.blocks.push(format!("{title}\n{block}")),
            None => self.blocks.push(block),
        }
    }
}

impl PlanFormat for PlanText {
    fn name(&self, value: &str) -> String {
        names::shorten_hashes(value)
    }

    fn sentence(&mut self, text: &str) {
        self.push(text.to_owned());
    }

    fn section(&mut self, title: &str) {
        if let Some(empty) = self.title.replace(title.to_lowercase()) {
            self.blocks.push(empty);
        }
    }

    fn table(&mut self, columns: &[&str], rows: &[Vec<String>]) {
        let mut table = Table::new(columns.iter().copied());
        for row in rows {
            table.push(row.iter().cloned());
        }
        self.push(table.render());
    }

    fn items(&mut self, items: &[String]) {
        self.push(indented(&items.join("\n")));
    }

    fn preformatted(&mut self, text: &str) {
        self.push(indented(text));
    }
}

impl View for ReleaseRequestView {
    fn text(&self) -> String {
        let inputs = &self.inputs;
        let verb = if self.dry_run == DryRun::On {
            "would ask"
        } else {
            "asked"
        };
        let mut text = format!(
            "{verb} the release workflow to {} {}@{} at {}",
            inputs.action, inputs.project, inputs.environment, inputs.commit
        );
        if !inputs.with.is_empty() {
            let _ = write!(text, "\nwith     {}", names::list(&inputs.with));
        }
        if !inputs.overrides.is_empty() {
            let _ = write!(text, "\nwaiving  {}", names::list(&inputs.overrides));
        }
        if let Some(reason) = &inputs.reason {
            let _ = write!(text, "\nreason   {reason}");
        }
        text
    }
}

impl View for CiRequestView {
    fn text(&self) -> String {
        let verb = match self.dry_run {
            DryRun::On => "dry run: would record",
            DryRun::Off => "recorded",
        };
        let mut table = Table::new(["record", "release", "commit", "by", "run"]);
        for record in &self.records {
            table.push([
                record.action.to_string(),
                record.address().to_string(),
                record.commit.to_string(),
                record.actor.clone(),
                record.run.to_string(),
            ]);
        }
        let mut text = format!("{verb}\n{}", table.render());
        if let Some(plan) = &self.plan {
            let _ = write!(text, "\n\n{}", plan_text(plan));
        }
        text
    }
}

impl View for CiApplyListView {
    fn text(&self) -> String {
        let mut text = if self.releases.is_empty() {
            "no pending releases".to_owned()
        } else {
            let mut table = Table::new(["release", "group", "projects"]);
            for release in &self.releases {
                table.push([
                    release.id.clone(),
                    release.group.clone(),
                    names::list(&release.projects),
                ]);
            }
            table.render()
        };
        if let Some(path) = &self.github_output {
            let _ = write!(text, "\n\nwrote the matrix to {}", path.display());
        }
        text
    }
}

impl View for CiApplyView {
    fn text(&self) -> String {
        let mut text = apply_text(&self.release);
        if self.dry_run == DryRun::On {
            text.insert_str(0, "dry run: nothing was changed\n\n");
        }
        text
    }
}

/// One release's report, and after it the report of each partner.
fn apply_text(report: &ReleaseReport) -> String {
    let mut rows = vec![
        (
            "release",
            format!("{}@{}", report.project, report.environment),
        ),
        ("desired", commit(report.desired.as_ref())),
        ("outcome", report.outcome.to_string()),
    ];
    if let Some(reason) = &report.reason {
        rows.push(("reason", reason.clone()));
    }
    let mut sections = vec![table::fields(rows)];
    if !report.gates.is_empty() {
        sections.push(gates(&report.gates));
    }
    let tasks = [
        ("prepare", &report.prepare),
        ("before", &report.before),
        ("finally", &report.finally),
    ];
    for (label, tasks) in tasks {
        match tasks {
            Some(TasksOutcome::Failed { output }) => {
                sections.push(format!("{label}  failed\n{}", indented(output)));
            }
            Some(outcome) => sections.push(format!("{label}  {outcome}")),
            None => {}
        }
    }
    if !report.instances.is_empty() {
        let mut table = Table::new(["instance", "live", "outcome"]);
        let mut failures = Vec::new();
        for reported in &report.instances {
            if let InstanceOutcome::Failed { output } = &reported.outcome {
                failures.push(indented(output));
            }
            table.push([
                instance(reported.instance.as_ref()),
                commit(reported.live.as_ref()),
                reported.outcome.to_string(),
            ]);
        }
        sections.push(table.render());
        sections.extend(failures);
    }
    sections.extend(report.partners.iter().map(apply_text));
    sections.join("\n\n")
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
    use serde_json::Value;
    use urepo_core::extension::Step;
    use urepo_core::model::Gate;
    use urepo_core::release::{
        GateState, InstancePlan, JointMember, JointPartner, JointRelease, PlanOutput,
        ReleaseStatusRow, StatusGroup,
    };
    use urepo_core::{ExitStatus, Exits};

    use super::*;

    fn plan() -> ReleasePlanView {
        ReleasePlanView {
            v: 1,
            project: "api".parse().expect("a project"),
            environment: "prod".parse().expect("an environment"),
            target: "9f2b7c10".parse().expect("a commit"),
            instances: vec![InstancePlan {
                instance: None,
                live: Some("7c1e0d4a".parse().expect("a commit")),
                steps: Some(PlanOutput::Text("deploy api\n".to_owned())),
            }],
            commits: vec!["5d3a9e21".parse().expect("a commit")],
            unaffected: vec!["web".parse().expect("a project")],
            gates: vec![GateReport {
                gate: Gate::Approvals,
                state: GateState::Held,
                reason: "1 of 2 approvals".to_owned(),
            }],
            joint: None,
            held: true,
        }
    }

    /// A plan with every field and every kind of value filled in.
    fn full_plan() -> ReleasePlanView {
        let mut plan = plan();
        plan.instances.push(InstancePlan {
            instance: Some("eu".parse().expect("an instance")),
            live: None,
            steps: Some(PlanOutput::Steps(vec![Step {
                on: "Hub Backend".to_owned(),
                action: "change".to_owned(),
                what: "image".to_owned(),
                undo: "previous image".to_owned(),
            }])),
        });
        plan.joint = Some(JointRelease {
            partners: vec![JointPartner {
                project: "portal".parse().expect("a project"),
                contract: "events".parse().expect("a contract"),
                needs: format!("b3:{}", "9e".repeat(32)).parse().expect("a hash"),
                desired: Some("3b8c0f11".parse().expect("a commit")),
                ready: true,
            }],
            members: vec![JointMember {
                project: "portal".parse().expect("a project"),
                target: "3b8c0f11".parse().expect("a commit"),
                gates: vec![GateReport {
                    gate: Gate::Window,
                    state: GateState::Passed,
                    reason: "inside the window of portal".to_owned(),
                }],
            }],
            alone: Some("1a2b3c4d".parse().expect("a commit")),
        });
        plan
    }

    /// Every string the JSON of `value` holds, but the names of states and
    /// kinds, which each surface words in its own way.
    fn strings(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::String(text) => {
                found.extend(text.lines().map(str::trim).map(str::to_owned));
            }
            Value::Array(values) => {
                for value in values {
                    strings(value, found);
                }
            }
            Value::Object(fields) => {
                for (key, value) in fields {
                    if key != "state" && key != "kind" {
                        strings(value, found);
                    }
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }

    #[test]
    fn every_value_of_a_plan_reaches_the_terminal_and_the_pull_request() {
        let plan = full_plan();
        let mut values = Vec::new();
        strings(&serde_json::to_value(&plan).unwrap(), &mut values);
        let text = plan_text(&plan);
        let markdown = plan.markdown();
        for value in values {
            let terminal = names::shorten_hashes(&value);
            assert!(
                text.contains(&terminal),
                "{terminal} is missing from:\n{text}"
            );
            assert!(
                markdown.contains(&value),
                "{value} is missing from:\n{markdown}"
            );
        }
    }

    #[test]
    fn a_plan_reads_from_what_is_live_to_what_it_leaves_alone() {
        let text = plan_text(&plan());
        let position = |needle: &str| {
            text.find(needle)
                .unwrap_or_else(|| panic!("{needle} in {text}"))
        };
        let order = [
            "Release api to prod at 9f2b7c10.",
            "7c1e0d4a",
            "steps\n  deploy api",
            "gates\ngate",
            "approvals  holds",
            "commits\n  5d3a9e21",
            "not affected\nweb",
        ];
        let positions: Vec<usize> = order.iter().map(|needle| position(needle)).collect();
        assert!(positions.is_sorted(), "{text}");
    }

    fn status_row(instance: &str, live: &str) -> ReleaseStatusRow {
        ReleaseStatusRow {
            project: "portal".parse().expect("a project"),
            environment: "prod".parse().expect("an environment"),
            instance: Some(instance.parse().expect("an instance")),
            live: Some(live.parse().expect("a commit")),
            latest: None,
            desired: Some("9f2b7c10".parse().expect("a commit")),
            held_by: None,
            contracts: Vec::new(),
        }
    }

    #[test]
    fn a_uniform_group_of_instances_is_one_line_with_its_count() {
        let view = ReleaseStatusView {
            v: 1,
            rows: (0..19)
                .map(|number| status_row(&format!("t{number}"), "9f2b7c10"))
                .collect(),
            groups: vec![StatusGroup {
                project: "portal".parse().expect("a project"),
                environment: "prod".parse().expect("an environment"),
                first: 0,
                instances: 19,
                uniform: true,
            }],
            disagreements: Vec::new(),
        };
        let text = view.text();
        assert_eq!(text.lines().count(), 2, "{text}");
        assert!(text.contains("19 instances"), "{text}");
    }

    #[test]
    fn a_group_whose_instances_differ_shows_each() {
        let view = ReleaseStatusView {
            v: 1,
            rows: vec![status_row("eu", "9f2b7c10"), status_row("us", "7c1e0d4a")],
            groups: vec![StatusGroup {
                project: "portal".parse().expect("a project"),
                environment: "prod".parse().expect("an environment"),
                first: 0,
                instances: 2,
                uniform: false,
            }],
            disagreements: Vec::new(),
        };
        assert_eq!(view.text().lines().count(), 3);
    }

    #[test]
    fn a_held_plan_exits_3() {
        assert_eq!(plan().exit_status(), ExitStatus::Held);
    }
}
