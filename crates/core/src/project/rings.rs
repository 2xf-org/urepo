//! Projects that need each other, through a ring of links.

use std::collections::BTreeSet;

use urepo_api::{Config, FILE, Link, Project};

use crate::links;
use crate::project::error::ProjectError;

/// Checks that no project needs itself to build, through its links. A ring
/// that holds a link that only the tests need is legal.
///
/// # Errors
///
/// [`ProjectError::File`] for the first ring, from the project first by
/// name. It names each link and where it comes from. Its line and its fix
/// are those of the first link that `urepo.toml` states, or else the fix
/// adds the first link to `without`.
pub(crate) fn check(config: &Config, projects: &[Project]) -> Result<(), ProjectError> {
    let by_name = links::by_name(projects);
    for project in projects {
        let Some(ring) = ring(project, &by_name) else {
            continue;
        };
        let names: Vec<&str> = ring.iter().map(|(from, _)| *from).collect();
        let written = ring.iter().position(|(_, link)| link.from == FILE);
        let said: Vec<String> = ring
            .iter()
            .enumerate()
            .map(|(index, (from, link))| {
                let place = if Some(index) == written {
                    "in urepo.toml".to_owned()
                } else {
                    format!("in {}", link.from)
                };
                format!("{from} needs {} {place}", link.project)
            })
            .collect();
        let message = match names.as_slice() {
            [one] => format!("{one} needs itself: {}", said.join("")),
            [first, second] => format!("{first} and {second} need each other: {}", listed(&said)),
            [rest @ .., last] => format!(
                "{}, and {last} need each other: {}",
                rest.join(", "),
                listed(&said)
            ),
            [] => continue,
        };
        let (line, fix) = match written {
            Some(index) => {
                let (from, link) = ring[index];
                let key = format!("project.{from}.needs");
                (
                    config.line(&key),
                    format!("remove \"{}\" from {key}", link.project),
                )
            }
            None => {
                let (from, link) = ring[0];
                (
                    None,
                    format!("add \"{}\" to project.{from}.without", link.project),
                )
            }
        };
        return Err(ProjectError::File { line, message, fix });
    }
    Ok(())
}

/// The links of a ring that starts at `start` and comes back to it, each
/// with the project that states it, or `None` when there is no such ring.
fn ring<'projects>(
    start: &'projects Project,
    by_name: &links::ByName<'projects>,
) -> Option<Vec<(&'projects str, &'projects Link)>> {
    let mut path: Vec<(&str, &Link)> = Vec::new();
    let mut choices: Vec<Vec<&Link>> = vec![builds(start)];
    let mut done: BTreeSet<&str> = BTreeSet::new();
    while let Some(next) = choices.last_mut() {
        let Some(link) = next.pop() else {
            choices.pop();
            if let Some((_, link)) = path.pop() {
                done.insert(link.project.as_str());
            }
            continue;
        };
        let from = path
            .last()
            .map_or(start.name.as_str(), |(_, last)| last.project.as_str());
        path.push((from, link));
        if link.project == start.name {
            return Some(path);
        }
        let seen = |name: &str| path[..path.len() - 1].iter().any(|(from, _)| *from == name);
        match by_name.get(link.project.as_str()) {
            Some(needed) if !seen(&needed.name) && !done.contains(needed.name.as_str()) => {
                choices.push(builds(needed));
            }
            _ => {
                path.pop();
            }
        }
    }
    None
}

/// The links that `project` needs to build, last first.
fn builds(project: &Project) -> Vec<&Link> {
    project
        .needs
        .iter()
        .rev()
        .filter(|link| !link.only_tests)
        .collect()
}

/// `said` joined with commas and a last `and`, such as `x, and y`.
fn listed(said: &[String]) -> String {
    match said.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{}, and {last}", rest.join(", ")),
        _ => said.join(""),
    }
}

#[cfg(test)]
mod tests {
    use urepo_api::Workspace;

    use super::*;

    fn project(name: &str, needs: &[(&str, &str)]) -> Project {
        Project {
            name: name.to_owned(),
            path: name.to_owned(),
            lang: "python".to_owned(),
            workspace: Workspace::default(),
            locked: None,
            needs: needs
                .iter()
                .map(|(project, from)| Link {
                    project: (*project).to_owned(),
                    from: (*from).to_owned(),
                    only_tests: false,
                })
                .collect(),
            deploy: None,
            tasks: Vec::new(),
            services: None,
            tools: Vec::new(),
            failure: None,
        }
    }

    fn checked(projects: &[Project]) -> Result<(), String> {
        let mut config = Config::default();
        config.lines.insert("project.d.needs".to_owned(), 23);
        check(&config, projects).map_err(|error| error.to_string())
    }

    #[test]
    fn a_link_of_the_file_that_closes_a_ring_is_to_be_removed() {
        let projects = [
            project("a", &[("d", "a/pyproject.toml")]),
            project("d", &[("a", "urepo.toml")]),
        ];
        assert_eq!(
            checked(&projects).unwrap_err(),
            "urepo.toml:23: a and d need each other: a needs d in a/pyproject.toml, and d needs a in urepo.toml\n  fix: remove \"a\" from project.d.needs"
        );
    }

    #[test]
    fn a_ring_of_manifests_is_cut_with_without() {
        let projects = [
            project("a", &[("b", "a/pyproject.toml")]),
            project("b", &[("c", "b/pyproject.toml")]),
            project("c", &[("a", "c/pyproject.toml")]),
        ];
        assert_eq!(
            checked(&projects).unwrap_err(),
            "a, b, and c need each other: a needs b in a/pyproject.toml, b needs c in b/pyproject.toml, and c needs a in c/pyproject.toml\n  fix: add \"b\" to project.a.without"
        );
    }

    #[test]
    fn a_ring_through_a_link_of_the_tests_is_legal() {
        let mut projects = [
            project("a", &[("b", "a/Cargo.toml")]),
            project("b", &[("c", "b/Cargo.toml")]),
            project("c", &[("a", "c/Cargo.toml")]),
        ];
        assert!(checked(&projects).is_err());
        projects[2].needs[0].only_tests = true;
        assert_eq!(checked(&projects), Ok(()));
    }

    #[test]
    fn links_without_a_ring_pass() {
        let projects = [
            project("a", &[("b", "a/pyproject.toml"), ("d", "a/pyproject.toml")]),
            project("b", &[("d", "b/pyproject.toml")]),
            project("d", &[]),
        ];
        assert_eq!(checked(&projects), Ok(()));
    }
}
