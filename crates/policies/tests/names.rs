//! Enforces two rules of `AGENTS.md` on the words of the code:
//! - `urepo-core` names no language, no host, and no forge, outside its
//!   tests.
//! - The packages use no word of the old design in a name or a string,
//!   except in the errors that name a key of the old design and its new
//!   form.
//!
//! A word is a part of an identifier between `_` or a change of case, each
//! run of such parts joined, such as `github` in `GitHubForge`, or a word of
//! a string or a doc comment.

use std::path::Path;

use syn::visit::{self, Visit};
use syn::{Attribute, File, Ident, Item, LitStr};
use urepo_policies::{Metadata, Tree};

/// The words that name a language, a host, or a forge.
const OUTSIDE_WORDS: [&str; 17] = [
    "python",
    "uv",
    "npm",
    "pnpm",
    "yarn",
    "bun",
    "cargo",
    "js",
    "javascript",
    "wrangler",
    "railway",
    "pulumi",
    "github",
    "compose",
    "docker",
    "cloudflare",
    "pytest",
];

/// The words of the old design. `workspace` and `record` are not here: the
/// design names the workspaces of a language in the answer to `find`, and the
/// record of the deploys as a question of the forge.
const OLD_WORDS: [&str; 7] = [
    "store", "stack", "release", "current", "stale", "exec", "activate",
];

/// The only strings of the packages that can hold a word of the old
/// design: the parts of the errors for a key of the old design, which name
/// that key and its new form, as `crates/core/tests/file_errors/cases/old-*`
/// show them.
const MIGRATIONS: [&str; 3] = [
    "release",
    "store",
    "write deploy in [project.<name>] of each project that is deployed, and remove [release]",
];

/// The strings of the packages that hold a word of the old design
/// because a host's program needs it: the migrations, and the command
/// `pulumi stack`, whose state of each environment the design names.
const ALLOWED: [&str; 4] = [MIGRATIONS[0], MIGRATIONS[1], MIGRATIONS[2], "stack"];

/// The keys of `urepo.toml` that the design names with a word of a host,
/// which the core reads as strings.
const KEYS: [&str; 1] = ["compose"];

/// Identifiers that other packages name: a method of `urepo-sys` or of the
/// standard library, such as `store` of an atomic, of the runtime of
/// Tokio, and the field of `urepo-api` for the key `compose`.
const FOREIGN: [&str; 7] = [
    "current_folder",
    "compose",
    "current_dir",
    "new_current_thread",
    "exec",
    "CLOEXEC",
    "store",
];

/// The source folders of the packages of urepo.
const SOURCES: [&str; 5] = [
    "crates/api/src",
    "crates/sys/src",
    "crates/core/src",
    "crates/cli/src",
    "crates/ext",
];

/// The words of identifiers, strings, and doc comments of a file, outside
/// `#[cfg(test)]` items, and outside the strings of `skipped`.
#[derive(Default)]
struct Words {
    found: Vec<String>,
    skipped: &'static [&'static str],
}

impl Words {
    fn add_identifier(&mut self, identifier: &str) {
        let mut parts: Vec<String> = Vec::new();
        let mut word = String::new();
        for character in identifier.chars() {
            if (character == '_' || character.is_ascii_uppercase()) && !word.is_empty() {
                parts.push(std::mem::take(&mut word));
            }
            if character != '_' {
                word.push(character.to_ascii_lowercase());
            }
        }
        if !word.is_empty() {
            parts.push(word);
        }
        for start in 0..parts.len() {
            for end in start + 1..=parts.len() {
                self.push(&parts[start..end].concat());
            }
        }
    }

    fn add_text(&mut self, text: &str) {
        for word in text.split(|character: char| !character.is_ascii_alphanumeric()) {
            self.push(&word.to_ascii_lowercase());
        }
    }

    fn push(&mut self, word: &str) {
        if !word.is_empty() {
            self.found.push(word.to_owned());
        }
    }
}

fn is_test(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        attribute.path().is_ident("cfg")
            && attribute
                .parse_args::<Ident>()
                .is_ok_and(|argument| argument == "test")
    })
}

impl Visit<'_> for Words {
    fn visit_item(&mut self, item: &Item) {
        let attributes = match item {
            Item::Mod(module) => &module.attrs,
            Item::Fn(function) => &function.attrs,
            Item::Impl(block) => &block.attrs,
            _ => return visit::visit_item(self, item),
        };
        if !is_test(attributes) {
            visit::visit_item(self, item);
        }
    }

    fn visit_ident(&mut self, identifier: &Ident) {
        let identifier = identifier.to_string();
        if !FOREIGN.contains(&identifier.as_str()) {
            self.add_identifier(&identifier);
        }
    }

    fn visit_lit_str(&mut self, literal: &LitStr) {
        let value = literal.value();
        if !self.skipped.contains(&value.as_str()) {
            self.add_text(&value);
        }
    }
}

/// The words of `text`, Rust source, outside its tests and the strings of
/// `skipped`.
fn words(text: &str, skipped: &'static [&'static str]) -> Vec<String> {
    let file: File = syn::parse_file(text).expect("a Rust file of the workspace parses");
    let mut words = Words {
        found: Vec::new(),
        skipped,
    };
    words.visit_file(&file);
    words.found
}

/// Each file below `folder` of the workspace that is not a test, with the
/// words of `banned` that it uses outside the strings of `skipped`.
fn uses(folder: &str, banned: &[&str], skipped: &'static [&'static str]) -> Vec<String> {
    let root = Metadata::read().workspace_root;
    let mut found = Vec::new();
    for path in Tree::files(&root.join(folder), "rs", &["tests"]) {
        if path.file_name().is_some_and(|name| name == "tests.rs") {
            continue;
        }
        let relative = path.strip_prefix(&root).unwrap_or(&path);
        let mut used: Vec<String> = words(&Tree::read(&path), skipped)
            .into_iter()
            .filter(|word| banned.contains(&word.as_str()))
            .collect();
        used.sort();
        used.dedup();
        if !used.is_empty() {
            found.push(format!(
                "{}: {}",
                Path::new(relative).display(),
                used.join(", ")
            ));
        }
    }
    found
}

#[test]
fn the_core_names_no_language_host_or_forge() {
    let found = uses("crates/core/src", &OUTSIDE_WORDS, &KEYS);
    assert!(
        found.is_empty(),
        "the core names what an extension knows:\n  {}",
        found.join("\n  ")
    );
}

#[test]
fn the_packages_use_no_word_of_the_old_design() {
    let mut found = Vec::new();
    for folder in SOURCES {
        found.extend(uses(folder, &OLD_WORDS, &ALLOWED));
    }
    assert!(
        found.is_empty(),
        "words of the old design:\n  {}",
        found.join("\n  ")
    );
}

#[test]
fn words_come_from_identifiers_strings_and_docs_and_not_from_tests() {
    let text = "/// Reads the uv lock.\nfn read_cargo_lock() { let x = \"npm run\"; }\n#[cfg(test)]\nmod tests { fn python() {} }\nstruct GitHubForge;\n";
    let found = words(text, &[]);
    for word in ["uv", "cargo", "npm", "git", "hub", "forge", "github"] {
        assert!(
            found.contains(&word.to_owned()),
            "{word} is missing from {found:?}"
        );
    }
    assert!(!found.contains(&"python".to_owned()));
}

#[test]
fn a_word_of_the_old_design_passes_only_in_an_error_for_its_key() {
    let migration = "const OLD: [(&str, &str); 1] = [(\"store\", \"write [cache]\")];\n";
    assert!(!words(migration, &MIGRATIONS).contains(&"store".to_owned()));
    let other = "/// Reads the store.\nconst TEXT: &str = \"the store is stale\";\n";
    let found = words(other, &MIGRATIONS);
    assert!(found.contains(&"store".to_owned()), "{found:?}");
    assert!(found.contains(&"stale".to_owned()), "{found:?}");
}
