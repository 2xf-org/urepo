//! The one-home policy: each mechanism lives in one place, from `crates/policies/homes.toml`.
//! Every place it is written today is listed with its count, and the list may only shrink.

use std::collections::BTreeMap;

use serde::Deserialize;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ExprCall, ExprMethodCall, ImplItemFn, Item, ItemConst, ItemFn, ItemStatic,
    LitStr, Macro,
};

use crate::source::{self, Crate, MacroTokens};

/// The contents of `homes.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Homes {
    /// Each mechanism and where it is written.
    pub mechanism: Vec<Mechanism>,
}

/// One mechanism, the code that writes it, and the places it may be written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mechanism {
    /// Its name in messages.
    pub name: String,
    /// What finds it in the code.
    pub find: Find,
    /// The folders of the crates searched, relative to the workspace root: every file reached
    /// from their `lib.rs`.
    pub crates: Vec<String>,
    /// The files where the mechanism lives for good, relative to the workspace root.
    #[serde(default)]
    pub home: Vec<String>,
    /// The places outside a home where it is written today, which only shrink.
    #[serde(default)]
    pub site: Vec<Site>,
}

/// How a mechanism shows in the code.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Find {
    /// A call of a method or of a path function with this name.
    Call(String),
    /// A string literal equal to this text.
    Literal(String),
    /// A path under the workspace, `a/b`: a literal equal to it or under it, or a function or
    /// constant that holds each of its segments as a literal, as `.join("a").join("b")` does.
    Path(String),
    /// A variable's name: a literal of capitals, digits and `_` that starts with one of these.
    Variable(Vec<String>),
}

/// The count of one text of a mechanism in one file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    /// The file, relative to the workspace root.
    pub file: String,
    /// What was found: the name called, or the literal.
    pub text: String,
    /// How many times.
    pub count: usize,
}

impl Homes {
    /// Reads the text of a `homes.toml`.
    ///
    /// # Panics
    ///
    /// If the text is not a valid `homes.toml`.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        toml_edit::de::from_str(text).expect("homes.toml must parse")
    }

    /// One line for each way `crates` break the policy: an unknown crate in `crates`, a `home`
    /// file that does not exist in `crates`, a site that is in no home and above its listed
    /// count, and a listed site whose count is now above what the code has. `crates` are pairs
    /// of a crate's folder, relative to the workspace root, and the crate.
    #[must_use]
    pub fn violations(&self, crates: &[(&str, Crate)]) -> Vec<String> {
        let mut violations = Vec::new();
        for mechanism in &self.mechanism {
            for covered in &mechanism.crates {
                if !crates.iter().any(|(folder, _)| folder == covered) {
                    violations.push(format!(
                        "{}: homes.toml covers unknown crate `{covered}`",
                        mechanism.name
                    ));
                }
            }
            for home in &mechanism.home {
                let exists = crates.iter().any(|(folder, krate)| {
                    krate
                        .sources
                        .iter()
                        .any(|source| format!("{folder}/src/{}", source.path) == *home)
                });
                if !exists {
                    violations.push(format!(
                        "{}: home `{home}` in homes.toml does not exist: remove it",
                        mechanism.name
                    ));
                }
            }
            let found = mechanism.sites(crates);
            for site in &found {
                if mechanism.home.contains(&site.file) {
                    continue;
                }
                let listed = mechanism.listed(&site.file, &site.text);
                if site.count > listed {
                    violations.push(format!(
                        "{}: {} writes `{}` {} times, and homes.toml allows {listed}",
                        mechanism.name, site.file, site.text, site.count
                    ));
                }
            }
            for site in &mechanism.site {
                let count = found
                    .iter()
                    .find(|other| other.file == site.file && other.text == site.text)
                    .map_or(0, |other| other.count);
                if count < site.count {
                    violations.push(format!(
                        "{}: {} writes `{}` {count} times, and homes.toml still lists {}: lower it",
                        mechanism.name, site.file, site.text, site.count
                    ));
                }
            }
        }
        violations
    }
}

impl Mechanism {
    /// Every place the crates it covers among `crates` write the mechanism, by file and text,
    /// leaving out what exists only in tests.
    #[must_use]
    pub fn sites(&self, crates: &[(&str, Crate)]) -> Vec<Site> {
        let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
        for (folder, krate) in crates {
            if !self.crates.iter().any(|covered| covered == folder) {
                continue;
            }
            for source in krate.sources.iter().filter(|source| !source.test_only) {
                let mut finder = SiteFinder {
                    find: &self.find,
                    units: vec![Vec::new()],
                    found: Vec::new(),
                };
                finder.visit_file(&source.syntax);
                finder.close_unit();
                let path = format!("{folder}/src/{}", source.path);
                for text in finder.found {
                    *counts.entry((path.clone(), text)).or_default() += 1;
                }
            }
        }
        counts
            .into_iter()
            .map(|((file, text), count)| Site { file, text, count })
            .collect()
    }

    fn listed(&self, file: &str, text: &str) -> usize {
        self.site
            .iter()
            .find(|site| site.file == file && site.text == text)
            .map_or(0, |site| site.count)
    }
}

/// Walks a file and records each place the mechanism shows, outside `#[cfg(test)]` items.
struct SiteFinder<'find> {
    find: &'find Find,
    /// The literals of each function or constant being walked, innermost last.
    units: Vec<Vec<String>>,
    found: Vec<String>,
}

impl SiteFinder<'_> {
    fn literal(&mut self, value: String) {
        match self.find {
            Find::Literal(wanted) if &value == wanted => self.found.push(value),
            Find::Path(path) if &value == path || value.starts_with(&format!("{path}/")) => {
                self.found.push(path.clone());
            }
            Find::Path(_) => {
                if let Some(unit) = self.units.last_mut() {
                    unit.push(value);
                }
            }
            Find::Variable(prefixes) => {
                let named = prefixes
                    .iter()
                    .any(|prefix| value.starts_with(prefix.as_str()))
                    && value.chars().all(|letter| {
                        letter.is_ascii_uppercase() || letter.is_ascii_digit() || letter == '_'
                    });
                if named {
                    self.found.push(value);
                }
            }
            Find::Literal(_) | Find::Call(_) => {}
        }
    }

    fn open_unit(&mut self) {
        self.units.push(Vec::new());
    }

    /// Ends a function or constant: under `Find::Path`, it writes the path when its literals
    /// hold every segment.
    fn close_unit(&mut self) {
        let literals = self.units.pop().unwrap_or_default();
        if let Find::Path(path) = self.find {
            let whole = path
                .split('/')
                .all(|segment| literals.iter().any(|literal| literal == segment));
            if whole {
                self.found.push(path.clone());
            }
        }
    }
}

impl<'ast> Visit<'ast> for SiteFinder<'_> {
    fn visit_item(&mut self, node: &'ast Item) {
        if !source::item_attrs(node).is_some_and(source::is_test_only) {
            visit::visit_item(self, node);
        }
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        self.open_unit();
        visit::visit_item_fn(self, node);
        self.close_unit();
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if source::is_test_only(&node.attrs) {
            return;
        }
        self.open_unit();
        visit::visit_impl_item_fn(self, node);
        self.close_unit();
    }

    fn visit_item_const(&mut self, node: &'ast ItemConst) {
        self.open_unit();
        visit::visit_item_const(self, node);
        self.close_unit();
    }

    fn visit_item_static(&mut self, node: &'ast ItemStatic) {
        self.open_unit();
        visit::visit_item_static(self, node);
        self.close_unit();
    }

    fn visit_attribute(&mut self, _: &'ast Attribute) {}

    fn visit_lit_str(&mut self, node: &'ast LitStr) {
        self.literal(node.value());
    }

    fn visit_macro(&mut self, node: &'ast Macro) {
        for text in MacroTokens::of(node).strings {
            self.literal(text);
        }
        visit::visit_macro(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        if let Find::Call(name) = self.find
            && node.method == name
        {
            self.found.push(name.clone());
        }
        visit::visit_expr_method_call(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let (Find::Call(name), Expr::Path(called)) = (self.find, &*node.func) {
            let segments = &called.path.segments;
            if segments.len() > 1 && segments.last().is_some_and(|last| last.ident == name) {
                self.found.push(name.clone());
            }
        }
        visit::visit_expr_call(self, node);
    }
}
