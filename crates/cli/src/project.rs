//! The `project` group: the projects the graph resolved.

use clap::{Args, Subcommand};
use urepo_core::graph::{ProjectListView, ProjectShowView};
use urepo_core::model::ExtensionName;

use crate::context::Context;
use crate::names;
use crate::table::{self, Table};
use crate::view::{Report, View};

/// The arguments of `urepo project`.
#[derive(Args, Debug)]
pub(crate) struct Arguments {
    #[command(subcommand)]
    action: Action,
}

/// The commands of the `project` group.
#[derive(Debug, Subcommand)]
enum Action {
    /// List every project with its extensions and folder.
    List,
    /// Show one project: its dependencies, tasks, tools, stack and release tables.
    Show {
        /// The project, such as `hub/api`.
        project: String,
    },
}

/// Runs the action of `arguments` and reports its view.
pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report> {
    let graph = context.graph().await?;
    match arguments.action {
        Action::List => context.report(&graph.project_list()),
        Action::Show { project } => context.report(&graph.project_show(&project)?),
    }
}

/// One column says where each project comes from: its origin, then every
/// other extension that detects it, as `explicit + cargo` or `cargo + uv`.
impl View for ProjectListView {
    fn text(&self) -> String {
        let mut table = Table::new(["project", "path", "origin"]);
        for project in &self.projects {
            let origin = project.origin.to_string();
            let mut sources = vec![origin.as_str()];
            sources.extend(
                project
                    .extensions
                    .iter()
                    .map(ExtensionName::as_str)
                    .filter(|extension| *extension != origin),
            );
            table.push([
                project.name.to_string(),
                project.path.clone(),
                sources.join(" + "),
            ]);
        }
        table.render()
    }
}

impl View for ProjectShowView {
    fn text(&self) -> String {
        let project = &self.project;
        let mut sections = vec![table::fields([
            ("project", project.name.to_string()),
            ("path", self.path.clone()),
            ("origin", project.origin.to_string()),
            ("extensions", names::list(&self.extensions)),
            ("depends", names::list(&project.depends)),
            ("requires", names::list(&project.requires)),
            ("dependencies", names::list(&self.dependencies)),
            ("dependents", names::list(&self.dependents)),
        ])];
        if !project.tasks.is_empty() {
            let mut table = Table::new(["task", "supplier", "description"]);
            for task in project.tasks.values() {
                table.push([
                    task.name.to_string(),
                    task.supplier.id().to_owned(),
                    task.description.clone().unwrap_or_default(),
                ]);
            }
            sections.push(table.render());
        }
        if !self.tools.is_empty() {
            let mut table = Table::new(["tool", "version"]);
            for (tool, version) in &self.tools {
                table.push([tool.to_string(), version.to_string()]);
            }
            sections.push(table.render());
        }
        let mut owned = Vec::new();
        if let Some(stack) = &project.stack {
            let files: Vec<String> = stack
                .compose
                .iter()
                .map(|file| file.display().to_string())
                .collect();
            owned.push(("stack", files.join(", ")));
        }
        if !project.images.is_empty() {
            let images: Vec<_> = project.images.keys().collect();
            owned.push(("images", names::list(&images)));
        }
        if !project.releases.is_empty() {
            let environments: Vec<_> = project.releases.keys().collect();
            owned.push(("releases", names::list(&environments)));
        }
        if !owned.is_empty() {
            sections.push(table::fields(owned));
        }
        sections.join("\n\n")
    }
}

#[cfg(test)]
mod tests {
    use urepo_core::graph::ProjectListEntry;
    use urepo_core::model::Origin;

    use super::*;

    fn entry(name: &str, origin: Origin, extensions: &[&str]) -> ProjectListEntry {
        ProjectListEntry {
            name: name.parse().expect("a valid name"),
            origin,
            extensions: extensions
                .iter()
                .map(|extension| extension.parse().expect("a valid extension"))
                .collect(),
            path: name.to_owned(),
        }
    }

    #[test]
    fn the_origin_column_names_the_origin_once_and_then_every_other_extension() {
        let cargo: ExtensionName = "cargo".parse().expect("a valid extension");
        let view = ProjectListView {
            v: 1,
            projects: vec![
                entry("api", Origin::Extension(cargo.clone()), &["cargo"]),
                entry("both", Origin::Extension(cargo), &["cargo", "uv"]),
                entry("docs", Origin::Explicit, &[]),
                entry("web", Origin::Explicit, &["js"]),
            ],
        };
        let origins: Vec<String> = view
            .text()
            .lines()
            .skip(1)
            .map(|line| {
                line.split_whitespace()
                    .skip(2)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        assert_eq!(
            origins,
            ["cargo", "cargo + uv", "explicit", "explicit + js"]
        );
    }
}
