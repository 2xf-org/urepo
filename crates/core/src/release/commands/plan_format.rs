//! The surfaces a plan is written on, and the walk over a plan that both
//! follow: the terminal's text and the Markdown of a release pull request.
//!
//! [`ReleasePlanView::write`] is the only code that reads a plan's fields for
//! people, so a field it writes reaches every surface.

use std::fmt::Write as _;

use crate::release::commands::release_plan_view::ReleasePlanView;
use crate::release::gates::gate_report::GateReport;
use crate::release::reconciler::table_commands::PlanOutput;

/// One surface a plan is written on. [`ReleasePlanView::write`] calls these in the
/// plan's order; each surface decides only how a block looks.
pub trait PlanFormat {
    /// A name or a commit inside a sentence, marked as the surface marks
    /// code.
    fn name(&self, value: &str) -> String;
    /// A sentence of its own.
    fn sentence(&mut self, text: &str);
    /// The start of a section with this title.
    fn section(&mut self, title: &str);
    /// A table: its column names, then its rows, a cell per column.
    fn table(&mut self, columns: &[&str], rows: &[Vec<String>]);
    /// A list of items.
    fn items(&mut self, items: &[String]);
    /// Text shown as it was printed, such as a `plan` command's output.
    fn preformatted(&mut self, text: &str);
}

impl ReleasePlanView {
    /// Writes the plan on `format`: the release, each instance with what is
    /// live and what would change, the steps, the gates, the joint release,
    /// the commits, and the projects left alone.
    pub fn write(&self, format: &mut dyn PlanFormat) {
        let sentence = format!(
            "Release {} to {} at {}.",
            format.name(self.project.as_str()),
            format.name(self.environment.as_str()),
            format.name(&self.target.to_string())
        );
        format.sentence(&sentence);
        let rows: Vec<Vec<String>> = self
            .instances
            .iter()
            .map(|planned| {
                let change = match &planned.steps {
                    None if planned.live.as_ref() == Some(&self.target) => "already live",
                    None => "apply",
                    Some(_) => "the steps below",
                };
                vec![
                    instance_name(planned.instance.as_ref()),
                    planned
                        .live
                        .as_ref()
                        .map_or_else(|| "nothing".to_owned(), ToString::to_string),
                    change.to_owned(),
                ]
            })
            .collect();
        format.table(&["instance", "live", "change"], &rows);
        for planned in &self.instances {
            let Some(steps) = &planned.steps else {
                continue;
            };
            match &planned.instance {
                Some(name) => format.section(&format!("Steps of {name}")),
                None => format.section("Steps"),
            }
            match steps {
                PlanOutput::Text(output) => format.preformatted(output.trim_end()),
                PlanOutput::Steps(steps) => {
                    let items: Vec<String> = steps
                        .iter()
                        .map(|step| {
                            format!(
                                "{} {} {} (undo: {})",
                                step.on, step.action, step.what, step.undo
                            )
                        })
                        .collect();
                    format.items(&items);
                }
            }
        }
        format.section("Gates");
        gates(format, &self.gates);
        if let Some(joint) = &self.joint {
            format.section("Joint release");
            let mut items = Vec::new();
            for partner in &joint.partners {
                let now = partner.desired.as_ref().map_or_else(
                    || "no release file".to_owned(),
                    |commit| format.name(&commit.to_string()),
                );
                let state = if partner.ready { "ready" } else { "waiting" };
                items.push(format!(
                    "{} must target a commit with contract hash {} of {}; it targets {now} ({state})",
                    format.name(partner.project.as_str()),
                    format.name(&partner.needs.to_string()),
                    format.name(partner.contract.as_str())
                ));
            }
            for member in &joint.members {
                items.push(format!(
                    "{} moves with it to {}",
                    format.name(member.project.as_str()),
                    format.name(&member.target.to_string())
                ));
            }
            format.items(&items);
            let alone = match &joint.alone {
                Some(alone) => format!(
                    "The newest commit that can still be released alone is {}.",
                    format.name(&alone.to_string())
                ),
                None => "No commit of the project can be released alone.".to_owned(),
            };
            format.sentence(&alone);
            for member in &joint.members {
                format.section(&format!("Gates of {}", member.project));
                gates(format, &member.gates);
            }
        }
        format.section("Commits");
        if self.commits.is_empty() {
            format.sentence("None change the project.");
        } else {
            let items: Vec<String> = self
                .commits
                .iter()
                .map(|commit| format.name(&commit.to_string()))
                .collect();
            format.items(&items);
        }
        format.section("Not affected");
        if self.unaffected.is_empty() {
            format.sentence("No other project takes part in this environment.");
        } else {
            let names: Vec<String> = self
                .unaffected
                .iter()
                .map(|project| format.name(project.as_str()))
                .collect();
            format.sentence(&names.join(", "));
        }
    }

    /// The plan in Markdown, as the body of the release pull request.
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut markdown = Markdown::default();
        self.write(&mut markdown);
        markdown.text
    }
}

/// An instance's name, or `(unnamed)`.
fn instance_name(name: Option<&impl ToString>) -> String {
    name.map_or_else(|| "(unnamed)".to_owned(), ToString::to_string)
}

/// Each gate with its state and reason.
fn gates(format: &mut dyn PlanFormat, gates: &[GateReport]) {
    let rows: Vec<Vec<String>> = gates
        .iter()
        .map(|gate| {
            vec![
                gate.gate.to_string(),
                gate.state.to_string(),
                gate.reason.clone(),
            ]
        })
        .collect();
    format.table(&["gate", "state", "reason"], &rows);
}

/// GitHub's Markdown, blocks separated by a blank line.
#[derive(Default)]
struct Markdown {
    text: String,
}

impl Markdown {
    /// Starts a block after the blank line that ends the one before.
    fn block(&mut self) {
        if !self.text.is_empty() {
            self.text.push('\n');
        }
    }
}

impl PlanFormat for Markdown {
    fn name(&self, value: &str) -> String {
        format!("`{value}`")
    }

    fn sentence(&mut self, text: &str) {
        self.block();
        let _ = writeln!(self.text, "{text}");
    }

    fn section(&mut self, title: &str) {
        self.block();
        let _ = writeln!(self.text, "### {title}");
    }

    fn table(&mut self, columns: &[&str], rows: &[Vec<String>]) {
        self.block();
        let cell = |text: &str| text.replace('|', "\\|").replace('\n', "<br>");
        let header: Vec<String> = columns.iter().map(|column| cell(column)).collect();
        let _ = writeln!(self.text, "| {} |", header.join(" | "));
        let _ = writeln!(self.text, "|{}", " --- |".repeat(columns.len()));
        for row in rows {
            let cells: Vec<String> = row.iter().map(|text| cell(text)).collect();
            let _ = writeln!(self.text, "| {} |", cells.join(" | "));
        }
    }

    fn items(&mut self, items: &[String]) {
        self.block();
        for item in items {
            let _ = writeln!(self.text, "- {item}");
        }
    }

    fn preformatted(&mut self, text: &str) {
        self.block();
        let _ = writeln!(self.text, "```\n{text}\n```");
    }
}
