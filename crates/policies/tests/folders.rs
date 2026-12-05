//! Enforces the seams between the folders of `urepo-core`: a folder, such as
//! `project/`, reaches another folder only through the types of
//! `urepo-api`. It uses its own modules and the modules at the top of
//! `crates/core/src`, such as `hash` and `links`, which hold what more than
//! one folder uses.
//!
//! The parts of a folder, such as `task/run/` and `task/cache/`, hold the
//! same seam between each other: a file of one part reaches no other part,
//! and a file of the folder outside its parts reaches no part. Only a
//! `tests.rs` and the `mod.rs` of the folder join them.

use std::collections::BTreeSet;
use std::path::Path;

use syn::visit::{self, Visit};
use syn::{File, UseTree};
use urepo_policies::{Metadata, Tree};

/// The source folder of the core.
const CORE: &str = "crates/core/src";

/// The parts of the folders of the core that meet only through a seam.
const PARTS: [&str; 4] = ["task/change", "task/run", "task/cache", "deploy/build"];

/// The first two names after `crate::` of each path of a file, joined with
/// `/`, in `use` items and in expressions, such as `task/run`, or one name,
/// such as `hash`.
#[derive(Default)]
struct Reached {
    found: BTreeSet<String>,
}

impl Reached {
    fn add_use(&mut self, tree: &UseTree, prefix: Option<Vec<String>>) {
        let named = |prefix: &Option<Vec<String>>, name: String| {
            prefix.as_ref().map(|prefix| {
                let mut path = prefix.clone();
                path.push(name);
                path
            })
        };
        match tree {
            UseTree::Path(path) if prefix.is_none() && path.ident == "crate" => {
                self.add_use(&path.tree, Some(Vec::new()));
            }
            UseTree::Path(path) => {
                if let Some(path_now) = named(&prefix, path.ident.to_string()) {
                    if path_now.len() >= 2 {
                        self.found.insert(path_now[..2].join("/"));
                    } else {
                        self.add_use(&path.tree, Some(path_now));
                    }
                }
            }
            UseTree::Name(name) => {
                if let Some(path) = named(&prefix, name.ident.to_string()) {
                    self.found.insert(path.join("/"));
                }
            }
            UseTree::Rename(rename) => {
                if let Some(path) = named(&prefix, rename.ident.to_string()) {
                    self.found.insert(path.join("/"));
                }
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.add_use(item, prefix.clone());
                }
            }
            UseTree::Glob(_) => {
                if let Some(prefix) = prefix.filter(|prefix| !prefix.is_empty()) {
                    self.found.insert(prefix.join("/"));
                }
            }
        }
    }
}

impl Visit<'_> for Reached {
    fn visit_item_use(&mut self, item: &syn::ItemUse) {
        self.add_use(&item.tree, None);
    }

    fn visit_path(&mut self, path: &syn::Path) {
        let mut segments = path.segments.iter();
        if segments.next().is_some_and(|first| first.ident == "crate") {
            let names: Vec<String> = segments
                .take(2)
                .map(|segment| segment.ident.to_string())
                .collect();
            if !names.is_empty() {
                self.found.insert(names.join("/"));
            }
        }
        visit::visit_path(self, path);
    }
}

/// The paths after `crate::` that `text`, Rust source, uses.
fn reached(text: &str) -> BTreeSet<String> {
    let file: File = syn::parse_file(text).expect("a Rust file of the workspace parses");
    let mut reached = Reached::default();
    reached.visit_file(&file);
    reached.found
}

/// The part of `PARTS` that holds `path`, a path from the source folder of
/// the core with `/` between names, if any.
fn part_of(path: &str) -> Option<&'static str> {
    PARTS
        .iter()
        .copied()
        .find(|part| path.starts_with(&format!("{part}/")))
}

#[test]
fn a_folder_of_the_core_uses_no_other_folder() {
    let root = Metadata::read().workspace_root.join(CORE);
    let mut folders = BTreeSet::new();
    let mut shared = BTreeSet::new();
    for path in Tree::files(&root, "rs", &[]) {
        let relative = path.strip_prefix(&root).unwrap_or(&path);
        let mut parts = relative.iter();
        let first = parts
            .next()
            .map(|part| part.to_string_lossy().into_owned())
            .unwrap_or_default();
        if parts.next().is_some() {
            folders.insert(first);
        } else if first != "lib.rs" {
            shared.insert(first.trim_end_matches(".rs").to_owned());
        }
    }
    let mut crossed = Vec::new();
    for folder in &folders {
        for path in Tree::files(&root.join(folder), "rs", &[]) {
            let relative = path.strip_prefix(&root).unwrap_or(&path);
            let shown = relative.to_string_lossy().replace('\\', "/");
            let own = part_of(&shown);
            let joins = path.file_name().is_some_and(|name| name == "tests.rs")
                || shown == format!("{folder}/mod.rs");
            for reached in reached(&Tree::read(&path)) {
                let first = reached.split('/').next().unwrap_or_default();
                let other_folder = first != folder && !shared.contains(first);
                let other_part = !joins
                    && first == folder
                    && PARTS.contains(&reached.as_str())
                    && own != Some(reached.as_str());
                if other_folder || other_part {
                    crossed.push(format!(
                        "{}: crate::{}",
                        Path::new(CORE).join(relative).display(),
                        reached.replace('/', "::")
                    ));
                }
            }
        }
    }
    assert!(
        crossed.is_empty(),
        "a folder of the core uses another folder; use a type of urepo-api:\n  {}",
        crossed.join("\n  ")
    );
}

#[test]
fn every_path_after_crate_is_found() {
    let text = "use crate::config::FILE;\nuse crate::{hash, task::{run::Runner, cache}};\nfn f() { crate::deploy::build::x(); }\n";
    let found: Vec<String> = reached(text).into_iter().collect();
    assert_eq!(
        found,
        [
            "config/FILE",
            "deploy/build",
            "hash",
            "task/cache",
            "task/run"
        ]
    );
}

#[test]
fn a_part_of_a_folder_is_found_for_its_files() {
    assert_eq!(part_of("task/run/runner.rs"), Some("task/run"));
    assert_eq!(part_of("deploy/step.rs"), None);
    assert_eq!(part_of("deploy/build/store.rs"), Some("deploy/build"));
}
