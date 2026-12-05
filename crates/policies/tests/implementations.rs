//! `Sys` and `Child` are implemented only in `urepo-sys`: the real world, the simulated one,
//! and `Overlay`. A wrapper elsewhere would have to forward every method by hand, so no other
//! crate, and no test, implements either seam trait.

use std::path::Path;

use syn::visit::{self, Visit};
use syn::{File, ItemImpl};
use urepo_policies::{Metadata, Tree};

/// The folder searched, relative to the workspace root.
const SEARCHED: &str = "crates";

/// The one crate that may implement seam traits.
const SEAM: &str = "crates/sys";

/// The folders not searched: build output, fixtures, and the packages of the old design.
const SKIPPED: [&str; 5] = ["target", "fixtures", "old-core", "old-ext", "old-cli"];

/// The seam traits whose implementations belong only in `urepo-sys`.
const TRAITS: [&str; 2] = ["Sys", "Child"];

/// Collects the seam trait names implemented by `impl <Trait> for` blocks in a file.
#[derive(Default)]
struct Implementations {
    found: Vec<String>,
}

impl Visit<'_> for Implementations {
    fn visit_item_impl(&mut self, item: &ItemImpl) {
        if let Some((path, _)) = &item.trait_
            && let Some(segment) = path.segments.last()
            && TRAITS.iter().any(|name| segment.ident == name)
        {
            self.found.push(segment.ident.to_string());
        }
        visit::visit_item_impl(self, item);
    }
}

/// The seam traits that `text`, Rust source, implements.
fn implementations(text: &str) -> Vec<String> {
    let file: File = syn::parse_file(text).expect("a Rust file of the workspace parses");
    let mut found = Implementations::default();
    found.visit_file(&file);
    found.found
}

#[test]
fn only_the_seam_implements_sys_and_child() {
    let root = Metadata::read().workspace_root;
    let mut outside = Vec::new();
    for path in Tree::files(&root.join(SEARCHED), "rs", &SKIPPED) {
        let relative = path.strip_prefix(&root).unwrap_or(&path);
        if relative.starts_with(Path::new(SEAM)) {
            continue;
        }
        for trait_name in implementations(&Tree::read(&path)) {
            outside.push(format!("{}: impl {trait_name}", relative.display()));
        }
    }
    assert!(
        outside.is_empty(),
        "seam traits implemented outside {SEAM}; use `urepo_sys::Overlay`:\n  {}",
        outside.join("\n  ")
    );
}

#[test]
fn an_implementation_is_found_by_any_path_and_inside_a_function() {
    let planted = "\
        fn f() { struct W; impl urepo_sys::Sys for W {} }\n\
        impl Sys for X {}\n\
        impl urepo_sys::Child for Y {}\n";
    assert_eq!(implementations(planted), ["Sys", "Sys", "Child"]);
    assert!(implementations("impl Other for X {}\nimpl X { fn sys() {} }\n").is_empty());
}
