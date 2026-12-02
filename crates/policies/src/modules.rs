//! The module policy: which folders of a crate may name which, from its
//! `modules.toml`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use syn::visit::{self, Visit};
use syn::{Item, ItemMod, ItemUse, Macro, Path, UseTree, Visibility};

use crate::source::{Crate, MacroTokens, Source};

/// The contents of a `modules.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Modules {
    /// The files beside `lib.rs` that every folder may name and that may name every folder.
    pub root: Vec<String>,
    /// One entry per folder, planned folders included.
    pub module: Vec<Module>,
    /// Edges of today's code that the layering forbids.
    #[serde(default)]
    pub exception: Vec<Exception>,
}

/// A folder of the crate, or a file beside `lib.rs`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Module {
    /// The folder's name.
    pub name: String,
    /// Its layer; it may name folders of lower layers only.
    pub layer: u32,
    /// What it holds, in one sentence.
    pub responsibility: String,
    /// The folders it may name.
    pub may_use: Vec<String>,
}

/// A forbidden edge that today's code has, kept until the code stops having it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exception {
    /// The folder that names the item.
    pub from: String,
    /// The folder that holds it.
    pub to: String,
    /// The item named.
    pub item: String,
    /// Why it is there, and what removes it.
    pub reason: String,
}

/// One folder naming an item of another, as found in a file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Edge {
    /// The folder of the file that names the item.
    pub from: String,
    /// The folder that holds the item.
    pub to: String,
    /// The item, or `*` for a glob import.
    pub item: String,
    /// The file, relative to the crate's `src/` folder.
    pub file: String,
}

impl Modules {
    /// Reads the text of a `modules.toml`.
    ///
    /// # Panics
    ///
    /// If the text is not a valid `modules.toml`.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        toml_edit::de::from_str(text).expect("modules.toml must parse")
    }

    /// Every edge between two folders in the files of `krate`, except from the root files.
    #[must_use]
    pub fn edges(&self, krate: &Crate) -> Vec<Edge> {
        let root = Root::of(krate);
        let mut edges = BTreeSet::new();
        for source in &krate.sources {
            let Some(from) = source.module.first() else {
                continue;
            };
            if self.root.contains(from) {
                continue;
            }
            let mut finder = EdgeFinder {
                krate: &krate.name,
                root: &root,
                source,
                module: source.module.clone(),
                scopes: Vec::new(),
                edges: &mut edges,
            };
            finder.enter(&source.syntax.items);
            for item in &source.syntax.items {
                finder.visit_item(item);
            }
        }
        edges.into_iter().collect()
    }

    /// One line for each way `krate` breaks the policy: a folder without an entry, a listed
    /// module that no longer exists, an entry that may use an unknown folder, one of its own
    /// layer or above, or one it never names, a forbidden edge that is no exception, and an
    /// exception that no longer occurs or that the layers allow.
    #[must_use]
    pub fn violations(&self, krate: &Crate) -> Vec<String> {
        let mut violations = Vec::new();
        let layers: BTreeMap<&str, u32> = self
            .module
            .iter()
            .map(|module| (module.name.as_str(), module.layer))
            .collect();
        let folders = Root::of(krate).folders;
        for folder in &folders {
            if !layers.contains_key(folder.as_str()) && !self.root.contains(folder) {
                violations.push(format!("folder '{folder}' has no entry in modules.toml"));
            }
        }
        for module in &self.module {
            if !folders.contains(&module.name) {
                violations.push(format!(
                    "module '{}' in modules.toml does not exist in the crate: remove it",
                    module.name
                ));
            }
        }

        let edges = self.edges(krate);
        for module in &self.module {
            for used in &module.may_use {
                match layers.get(used.as_str()) {
                    None => violations.push(format!(
                        "module '{}' may use unknown module '{used}'",
                        module.name
                    )),
                    Some(layer) if *layer >= module.layer => violations.push(format!(
                        "module '{}' (layer {}) may use '{used}' (layer {layer}), which is not below it",
                        module.name, module.layer
                    )),
                    Some(_) => {
                        let named = edges
                            .iter()
                            .any(|edge| edge.from == module.name && edge.to == *used);
                        if !named {
                            violations.push(format!(
                                "module '{}' may use '{used}' without naming it: remove it",
                                module.name
                            ));
                        }
                    }
                }
            }
        }
        for edge in &edges {
            if self.allows(&edge.from, &edge.to) || self.excepts(edge) {
                continue;
            }
            violations.push(format!(
                "{} -> {}: `{}` in {}",
                edge.from, edge.to, edge.item, edge.file
            ));
        }
        for exception in &self.exception {
            if self.allows(&exception.from, &exception.to) {
                violations.push(format!(
                    "exception {} -> {} `{}` is an edge the layers allow: remove it",
                    exception.from, exception.to, exception.item
                ));
            } else if !edges.iter().any(|edge| {
                edge.from == exception.from
                    && edge.to == exception.to
                    && edge.item == exception.item
            }) {
                violations.push(format!(
                    "exception {} -> {} `{}` no longer occurs: remove it",
                    exception.from, exception.to, exception.item
                ));
            }
        }
        violations
    }

    fn allows(&self, from: &str, to: &str) -> bool {
        self.root.iter().any(|root| root == to)
            || self
                .module
                .iter()
                .any(|module| module.name == from && module.may_use.iter().any(|used| used == to))
    }

    fn excepts(&self, edge: &Edge) -> bool {
        self.exception.iter().any(|exception| {
            exception.from == edge.from && exception.to == edge.to && exception.item == edge.item
        })
    }
}

/// What `lib.rs` declares: its folders, and the folder each name it re-exports comes from.
struct Root {
    folders: BTreeSet<String>,
    exported: BTreeMap<String, String>,
}

impl Root {
    fn of(krate: &Crate) -> Self {
        let mut folders = BTreeSet::new();
        let mut exported = BTreeMap::new();
        let Some(lib) = krate.sources.iter().find(|source| source.module.is_empty()) else {
            return Self { folders, exported };
        };
        for item in &lib.syntax.items {
            match item {
                Item::Mod(declared) if declared.content.is_none() => {
                    folders.insert(declared.ident.to_string());
                }
                Item::Use(used) if !matches!(used.vis, Visibility::Inherited) => {
                    for (path, binding) in leaves(&used.tree) {
                        if let (Some(folder), Some(binding)) = (path.first(), binding) {
                            exported.insert(binding, folder.clone());
                        }
                    }
                }
                _ => {}
            }
        }
        Self { folders, exported }
    }
}

/// Each leaf of a use tree: its whole path, and the name it binds, which a glob has none of.
/// `self` in a group stands for the group's path.
pub(crate) fn leaves(tree: &UseTree) -> Vec<(Vec<String>, Option<String>)> {
    let mut found = Vec::new();
    collect_leaves(tree, &mut Vec::new(), &mut found);
    found
}

fn collect_leaves(
    tree: &UseTree,
    prefix: &mut Vec<String>,
    found: &mut Vec<(Vec<String>, Option<String>)>,
) {
    match tree {
        UseTree::Path(path) => {
            prefix.push(path.ident.to_string());
            collect_leaves(&path.tree, prefix, found);
            prefix.pop();
        }
        UseTree::Name(name) if name.ident == "self" => {
            found.push((prefix.clone(), prefix.last().cloned()));
        }
        UseTree::Name(name) => {
            let mut path = prefix.clone();
            path.push(name.ident.to_string());
            found.push((path, Some(name.ident.to_string())));
        }
        UseTree::Rename(rename) => {
            let mut path = prefix.clone();
            if rename.ident != "self" {
                path.push(rename.ident.to_string());
            }
            found.push((path, Some(rename.rename.to_string())));
        }
        UseTree::Glob(_) => {
            let mut path = prefix.clone();
            path.push("*".to_owned());
            found.push((path, None));
        }
        UseTree::Group(group) => {
            for item in &group.items {
                collect_leaves(item, prefix, found);
            }
        }
    }
}

/// The names one module scope binds: its imports, as whole crate paths, and its child modules.
#[derive(Default)]
struct Scope {
    imports: BTreeMap<String, Vec<String>>,
    children: BTreeSet<String>,
}

/// Walks one file and records the edges its paths make.
struct EdgeFinder<'walk> {
    /// The crate's own name, which a path may start with as it starts with `crate`.
    krate: &'walk str,
    root: &'walk Root,
    source: &'walk Source,
    module: Vec<String>,
    scopes: Vec<Scope>,
    edges: &'walk mut BTreeSet<Edge>,
}

impl EdgeFinder<'_> {
    /// Opens the scope of a module whose items are `items`. An inline module sees the names of
    /// the module around it, as `use super::*` gives a test module.
    fn enter(&mut self, items: &[Item]) {
        let mut scope = self
            .scopes
            .last()
            .map_or_else(Scope::default, |outer| Scope {
                imports: outer.imports.clone(),
                children: BTreeSet::new(),
            });
        for item in items {
            if let Item::Mod(declared) = item {
                scope.children.insert(declared.ident.to_string());
            }
        }
        self.scopes.push(scope);
        // An import may start with a name another import binds, so resolve twice.
        for _ in 0..2 {
            for item in items {
                let Item::Use(used) = item else {
                    continue;
                };
                if used.leading_colon.is_some() {
                    continue;
                }
                for (path, binding) in leaves(&used.tree) {
                    if let (Some(absolute), Some(binding)) = (self.resolve(&path), binding) {
                        self.scope().imports.insert(binding, absolute);
                    }
                }
            }
        }
    }

    fn scope(&mut self) -> &mut Scope {
        self.scopes
            .last_mut()
            .expect("a file opens its scope first")
    }

    /// The whole crate path that `path`, written in the current module, names, or `None` when
    /// it starts outside the crate or with a name of the module's own.
    fn resolve(&self, path: &[String]) -> Option<Vec<String>> {
        let scope = self.scopes.last()?;
        let (first, rest) = path.split_first()?;
        match first.as_str() {
            "crate" => Some(rest.to_vec()),
            name if name == self.krate => Some(rest.to_vec()),
            "self" => Some([self.module.as_slice(), rest].concat()),
            "super" => {
                let ups = path
                    .iter()
                    .take_while(|segment| *segment == "super")
                    .count();
                let kept = self.module.len().checked_sub(ups)?;
                Some([&self.module[..kept], &path[ups..]].concat())
            }
            name if scope.children.contains(name) => Some([self.module.as_slice(), path].concat()),
            name => scope
                .imports
                .get(name)
                .map(|absolute| [absolute.as_slice(), rest].concat()),
        }
    }

    /// Records the edge that a path written in the current module makes, if any.
    fn record(&mut self, path: &[String]) {
        let Some(absolute) = self.resolve(path) else {
            return;
        };
        let Some(first) = absolute.first() else {
            return;
        };
        let (to, item) = if self.root.folders.contains(first) {
            match absolute.get(1..) {
                Some(item) if !item.is_empty() => (first.clone(), item.join("::")),
                _ => return,
            }
        } else if let Some(folder) = self.root.exported.get(first) {
            (folder.clone(), first.clone())
        } else {
            return;
        };
        let from = &self.source.module[0];
        if &to != from {
            self.edges.insert(Edge {
                from: from.clone(),
                to,
                item,
                file: self.source.path.clone(),
            });
        }
    }
}

impl<'ast> Visit<'ast> for EdgeFinder<'_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        let Some((_, items)) = &node.content else {
            return;
        };
        self.module.push(node.ident.to_string());
        self.enter(items);
        for item in items {
            self.visit_item(item);
        }
        self.scopes.pop();
        self.module.pop();
    }

    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        if node.leading_colon.is_some() {
            return;
        }
        for (path, _) in leaves(&node.tree) {
            self.record(&path);
        }
    }

    fn visit_path(&mut self, node: &'ast Path) {
        if node.leading_colon.is_none() {
            let segments: Vec<String> = node
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect();
            self.record(&segments);
        }
        visit::visit_path(self, node);
    }

    fn visit_macro(&mut self, node: &'ast Macro) {
        for path in MacroTokens::of(node).paths {
            self.record(&path);
        }
        visit::visit_macro(self, node);
    }
}
