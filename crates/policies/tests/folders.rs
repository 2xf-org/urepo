//! Enforces the seams between the folders of `urepo-core`: a folder, such as
//! `project/`, reaches another folder only through the types of
//! `urepo-api`. It uses its own modules and the modules at the top of
//! `crates/core/src`, such as `hash` and `links`, which hold what more than
//! one folder uses.

use std::collections::BTreeSet;
use std::path::Path;

use syn::visit::{self, Visit};
use syn::{File, UseTree};
use urepo_policies::{Metadata, Tree};

/// The source folder of the core.
const CORE: &str = "crates/core/src";

/// The first name after `crate::` of each path of a file, in `use` items
/// and in expressions.
#[derive(Default)]
struct Reached {
    found: BTreeSet<String>,
}

impl Reached {
    fn add_use(&mut self, tree: &UseTree, under_crate: bool) {
        match tree {
            UseTree::Path(path) if !under_crate && path.ident == "crate" => {
                self.add_use(&path.tree, /* under_crate */ true);
            }
            UseTree::Path(path) if under_crate => {
                self.found.insert(path.ident.to_string());
            }
            UseTree::Name(name) if under_crate => {
                self.found.insert(name.ident.to_string());
            }
            UseTree::Rename(rename) if under_crate => {
                self.found.insert(rename.ident.to_string());
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.add_use(item, under_crate);
                }
            }
            _ => {}
        }
    }
}

impl Visit<'_> for Reached {
    fn visit_item_use(&mut self, item: &syn::ItemUse) {
        self.add_use(&item.tree, /* under_crate */ false);
    }

    fn visit_path(&mut self, path: &syn::Path) {
        let mut segments = path.segments.iter();
        if segments.next().is_some_and(|first| first.ident == "crate")
            && let Some(second) = segments.next()
        {
            self.found.insert(second.ident.to_string());
        }
        visit::visit_path(self, path);
    }
}

/// The first names after `crate::` that `text`, Rust source, uses.
fn reached(text: &str) -> BTreeSet<String> {
    let file: File = syn::parse_file(text).expect("a Rust file of the workspace parses");
    let mut reached = Reached::default();
    reached.visit_file(&file);
    reached.found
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
            for name in reached(&Tree::read(&path)) {
                if &name != folder && !shared.contains(&name) {
                    let relative = path.strip_prefix(&root).unwrap_or(&path);
                    crossed.push(format!(
                        "{}: crate::{name}",
                        Path::new(CORE).join(relative).display()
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
    let text = "use crate::config::FILE;\nuse crate::{hash, task::{Runner}};\nfn f() { crate::deploy::x(); }\n";
    let found: Vec<String> = reached(text).into_iter().collect();
    assert_eq!(found, ["config", "deploy", "hash", "task"]);
}
