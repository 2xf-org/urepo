//! The links between projects.

use std::collections::BTreeSet;

use urepo_api::Project;

use crate::path;

/// Each project that `project` needs, directly or through another, by name.
pub(crate) fn needed<'projects>(
    projects: &'projects [Project],
    project: &Project,
) -> Vec<&'projects Project> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut queue: Vec<&str> = project
        .needs
        .iter()
        .map(|link| link.project.as_str())
        .collect();
    let mut needed = Vec::new();
    while let Some(name) = queue.pop() {
        if name == project.name || !seen.insert(name) {
            continue;
        }
        if let Some(found) = projects.iter().find(|other| other.name == name) {
            queue.extend(found.needs.iter().map(|link| link.project.as_str()));
            needed.push(found);
        }
    }
    needed.sort_by(|left, right| left.name.cmp(&right.name));
    needed
}

/// The project whose folder holds `file`: the deepest of `projects` whose
/// folder is above it.
pub(crate) fn owner<'projects>(
    projects: &'projects [Project],
    file: &str,
) -> Option<&'projects Project> {
    projects
        .iter()
        .filter(|project| path::inside(file, &project.path))
        .max_by_key(|project| {
            if project.path == "." {
                0
            } else {
                project.path.len() + 1
            }
        })
}

#[cfg(test)]
mod tests {
    use urepo_api::Link;

    use super::*;

    fn project(name: &str, path: &str, needs: &[&str]) -> Project {
        Project {
            name: name.to_owned(),
            path: path.to_owned(),
            lang: "python".to_owned(),
            needs: needs
                .iter()
                .map(|needed| Link {
                    project: (*needed).to_owned(),
                    from: "urepo.toml".to_owned(),
                })
                .collect(),
            deploy: None,
            tasks: Vec::new(),
            unsupported: Vec::new(),
        }
    }

    #[test]
    fn a_project_needs_what_its_links_need() {
        let projects = [
            project("a", "a", &["d"]),
            project("d", "d", &["e"]),
            project("e", "e", &[]),
        ];
        let names: Vec<&str> = needed(&projects, &projects[0])
            .iter()
            .map(|project| project.name.as_str())
            .collect();
        assert_eq!(names, ["d", "e"]);
    }

    #[test]
    fn a_file_belongs_to_the_deepest_project_above_it() {
        let projects = [
            project("root", ".", &[]),
            project("a", "a", &[]),
            project("api", "a/api", &[]),
        ];
        let owner = |file| owner(&projects, file).map(|project| project.name.as_str());
        assert_eq!(owner("a/api/x.py"), Some("api"));
        assert_eq!(owner("a/x.py"), Some("a"));
        assert_eq!(owner("README.md"), Some("root"));
    }
}
