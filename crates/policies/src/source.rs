//! The Rust of one crate, parsed: every file reached from `lib.rs` through `mod` declarations,
//! with the module path it holds.

use std::collections::BTreeMap;
use std::path::Path;

use syn::buffer::Cursor;
use syn::parse::{ParseStream, Parser};
use syn::{Attribute, Expr, File, Item, Lit, Macro, Meta};

use crate::tree::Tree;

/// One parsed file of a crate.
pub struct Source {
    /// The module the file holds, from the crate root: `["store", "disk"]` for
    /// `src/store/disk.rs`, and empty for `lib.rs`.
    pub module: Vec<String>,
    /// The file's path relative to the crate's `src/` folder, with `/`.
    pub path: String,
    /// The parsed file.
    pub syntax: File,
    /// Whether the file exists only in the crate's own tests: its `mod` declaration, or one
    /// above it, is `#[cfg(test)]`.
    pub test_only: bool,
}

/// The files of one crate, in the order of their paths.
pub struct Crate {
    /// The crate's name as Rust spells it, such as `urepo_core`.
    pub name: String,
    /// Every file reached from `lib.rs`.
    pub sources: Vec<Source>,
}

impl Crate {
    /// Reads the crate whose `src/` folder is `src`, from `lib.rs`.
    ///
    /// # Panics
    ///
    /// If a file cannot be read or parsed, or a `mod` declaration names no file.
    #[must_use]
    pub fn read(name: &str, src: &Path) -> Self {
        Self::load(name, |path| {
            let full = src.join(path);
            full.is_file().then(|| Tree::read(&full))
        })
    }

    /// The crate made of `files`, pairs of a path under `src/` and its text, from `lib.rs`.
    ///
    /// # Panics
    ///
    /// If a file does not parse, or a `mod` declaration names no file.
    #[must_use]
    pub fn from_texts(name: &str, files: &[(&str, &str)]) -> Self {
        let files: BTreeMap<&str, &str> = files.iter().copied().collect();
        Self::load(name, |path| files.get(path).map(|text| (*text).to_owned()))
    }

    fn load(name: &str, read: impl Fn(&str) -> Option<String>) -> Self {
        let mut sources = Vec::new();
        let mut pending = vec![(Vec::new(), "lib.rs".to_owned(), false)];
        while let Some((module, path, test_only)) = pending.pop() {
            let text = read(&path).unwrap_or_else(|| panic!("{name}: {path} must exist"));
            let syntax =
                syn::parse_file(&text).unwrap_or_else(|error| panic!("{path} must parse: {error}"));
            let folder = children_folder(&path);
            for item in &syntax.items {
                let Item::Mod(declared) = item else {
                    continue;
                };
                if declared.content.is_some() {
                    continue;
                }
                let child = declared.ident.to_string();
                let file = path_attribute(&declared.attrs)
                    .map(|relative| join(parent(&path), &relative))
                    .or_else(|| {
                        [
                            join(&folder, &format!("{child}.rs")),
                            join(&folder, &format!("{child}/mod.rs")),
                        ]
                        .into_iter()
                        .find(|candidate| read(candidate).is_some())
                    })
                    .unwrap_or_else(|| panic!("{path}: `mod {child};` names no file"));
                let mut inner = module.clone();
                inner.push(child);
                pending.push((inner, file, test_only || is_test_only(&declared.attrs)));
            }
            sources.push(Source {
                module,
                path,
                syntax,
                test_only,
            });
        }
        sources.sort_by(|left, right| left.path.cmp(&right.path));
        Self {
            name: name.to_owned(),
            sources,
        }
    }
}

/// The folder that holds the files of the modules declared in the file at `path`: its own folder
/// for `lib.rs` and `mod.rs`, and a folder named after it otherwise.
fn children_folder(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    if name == "lib.rs" || name == "mod.rs" {
        parent(path).to_owned()
    } else {
        path.trim_end_matches(".rs").to_owned()
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// The value of a `#[path = "..."]` attribute.
fn path_attribute(attrs: &[Attribute]) -> Option<String> {
    attrs.iter().find_map(|attribute| match &attribute.meta {
        Meta::NameValue(pair) if pair.path.is_ident("path") => match &pair.value {
            Expr::Lit(literal) => match &literal.lit {
                Lit::Str(text) => Some(text.value()),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    })
}

/// Whether `attrs` hold `#[cfg(test)]`: the item exists only in the crate's own tests.
#[must_use]
pub(crate) fn is_test_only(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attribute| {
        attribute.path().is_ident("cfg")
            && attribute
                .parse_args::<syn::Ident>()
                .is_ok_and(|ident| ident == "test")
    })
}

/// What the tokens of a macro call name, read without knowing the macro: each path written as
/// identifiers joined by `::`, and each string literal.
#[derive(Debug, Default)]
pub(crate) struct MacroTokens {
    /// Each path, as its segments.
    pub(crate) paths: Vec<Vec<String>>,
    /// The value of each string literal.
    pub(crate) strings: Vec<String>,
}

impl MacroTokens {
    /// Reads the tokens of `called`, groups included.
    #[must_use]
    pub(crate) fn of(called: &Macro) -> Self {
        let mut found = Self::default();
        let read = |input: ParseStream<'_>| {
            found.scan(input.cursor());
            input.step(|cursor| {
                let mut rest = *cursor;
                while let Some((_, next)) = rest.token_tree() {
                    rest = next;
                }
                Ok(((), rest))
            })
        };
        read.parse2(called.tokens.clone())
            .expect("reading every token cannot fail");
        found
    }

    fn scan(&mut self, mut cursor: Cursor<'_>) {
        while !cursor.eof() {
            if let Some((inside, _, _, next)) = cursor.any_group() {
                self.scan(inside);
                cursor = next;
            } else if let Some((ident, next)) = cursor.ident() {
                let mut path = vec![ident.to_string()];
                let mut rest = next;
                while let Some((segment, after)) = double_colon(rest).and_then(Cursor::ident) {
                    path.push(segment.to_string());
                    rest = after;
                }
                self.paths.push(path);
                cursor = rest;
            } else if let Some((literal, next)) = cursor.literal() {
                if let Lit::Str(text) = Lit::new(literal) {
                    self.strings.push(text.value());
                }
                cursor = next;
            } else if let Some((_, next)) = cursor.token_tree() {
                cursor = next;
            }
        }
    }
}

/// The cursor after `::` at `cursor`, if `::` is there.
fn double_colon(cursor: Cursor<'_>) -> Option<Cursor<'_>> {
    let (first, rest) = cursor.punct()?;
    let (second, rest) = rest.punct()?;
    (first.as_char() == ':' && second.as_char() == ':').then_some(rest)
}

/// The attributes attached to `item`, if the item variant carries them.
pub(crate) fn item_attrs(item: &Item) -> Option<&[Attribute]> {
    match item {
        Item::Const(item) => Some(&item.attrs),
        Item::Enum(item) => Some(&item.attrs),
        Item::Fn(item) => Some(&item.attrs),
        Item::Impl(item) => Some(&item.attrs),
        Item::Macro(item) => Some(&item.attrs),
        Item::Mod(item) => Some(&item.attrs),
        Item::Static(item) => Some(&item.attrs),
        Item::Struct(item) => Some(&item.attrs),
        Item::Trait(item) => Some(&item.attrs),
        Item::Type(item) => Some(&item.attrs),
        Item::Use(item) => Some(&item.attrs),
        _ => None,
    }
}
