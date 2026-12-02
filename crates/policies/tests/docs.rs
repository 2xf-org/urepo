//! Enforces the documentation rule of `AGENTS.md` that a program can check: over every Markdown
//! page outside `.claude`, `target` and `.git`, each relative inline link leads to a file and
//! each anchor leads to a heading of its page.
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "these tests build pages on a real disk"
)]

use std::fs;

use urepo_policies::{Metadata, Page, Tree};

/// Folders that hold no page of ours.
const SKIPPED: [&str; 3] = [".claude", "target", ".git"];

/// The problems of a page with `text` at `name` in a workspace holding the other `files`.
fn problems(files: &[(&str, &str)], name: &str) -> Vec<String> {
    let root = tempfile::tempdir().expect("a temporary folder must open");
    for (path, text) in files {
        let path = root.path().join(path);
        fs::create_dir_all(path.parent().expect("a file is in a folder"))
            .expect("a folder must create");
        fs::write(path, text).expect("a page must write");
    }
    Page::read(&root.path().join(name))
        .broken_links(root.path())
        .into_iter()
        .map(|line| {
            line.replace(&root.path().display().to_string(), "")
                .replace('\\', "/")
        })
        .collect()
}

/// Guards against a link to a moved or deleted file, and against an anchor that names no heading,
/// in every page of the repository, whichever pages exist now.
#[test]
fn every_relative_link_leads_to_a_file_and_every_anchor_to_a_heading() {
    let root = Metadata::read().workspace_root;
    let mut violations = Vec::new();
    for path in Tree::files(&root, "md", &SKIPPED) {
        violations.extend(Page::read(&path).broken_links(&root));
    }
    assert!(
        violations.is_empty(),
        "links that lead nowhere:\n  {}",
        violations.join("\n  ")
    );
}

#[test]
fn a_link_to_a_missing_file_is_rejected() {
    let violations = problems(&[("README.md", "See [it](docs/gone.md).\n")], "README.md");
    assert_eq!(violations, ["/README.md: docs/gone.md (no such file)"]);
}

#[test]
fn an_anchor_without_a_heading_is_rejected() {
    let violations = problems(
        &[
            ("README.md", "See [it](docs/page.md#nowhere).\n"),
            ("docs/page.md", "# Page\n\n## Start here\n"),
        ],
        "README.md",
    );
    assert_eq!(
        violations,
        ["/README.md: docs/page.md#nowhere (no heading has this anchor)"]
    );
}

#[test]
fn an_anchor_on_the_page_itself_is_checked() {
    let violations = problems(
        &[("a.md", "# Top\n\n[ok](#top) and [bad](#bottom)\n")],
        "a.md",
    );
    assert_eq!(violations, ["/a.md: #bottom (no heading has this anchor)"]);
}

#[test]
fn an_anchor_on_a_folder_is_rejected() {
    let violations = problems(
        &[
            ("README.md", "[x](docs#top)\n"),
            ("docs/page.md", "# Top\n"),
        ],
        "README.md",
    );
    assert_eq!(violations, ["/README.md: docs#top (an anchor on a folder)"]);
}

#[test]
fn a_root_relative_link_starts_at_the_workspace_root() {
    let violations = problems(
        &[
            ("docs/deep/page.md", "[a](/AGENTS.md) [b](/missing.md)\n"),
            ("AGENTS.md", "# Rules\n"),
        ],
        "docs/deep/page.md",
    );
    assert_eq!(
        violations,
        ["/docs/deep/page.md: /missing.md (no such file)"]
    );
}

#[test]
fn links_that_lead_somewhere_pass() {
    let violations = problems(
        &[
            (
                "README.md",
                "[a](docs/page.md#start-here) [b](https://example.com/x) [c](mailto:a@b.c)\n\
                 [d](docs/page.md#start-here-1 \"title\") `[e](gone.md)`\n\
                 ```\n[f](gone.md)\n```\n",
            ),
            ("docs/page.md", "# Page\n\n## Start here\n\n## Start here\n"),
        ],
        "README.md",
    );
    assert_eq!(violations, Vec::<String>::new());
}

/// The characters of the dashes the style rules out: the em dash and the en dash.
const DASHES: [char; 2] = ['\u{2014}', '\u{2013}'];

/// Every line of `text` that holds an em or en dash, as `page:line`.
fn dashes(page: &str, text: &str) -> Vec<String> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| line.contains(DASHES))
        .map(|(index, _)| format!("{page}:{}", index + 1))
        .collect()
}

/// Guards that no Markdown page outside `.claude`, `target` and `.git` uses em or en dashes.
#[test]
fn every_markdown_page_has_no_em_or_en_dashes() {
    let root = Metadata::read().workspace_root;
    let mut violations = Vec::new();
    for path in Tree::files(&root, "md", &SKIPPED) {
        let relative = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        violations.extend(dashes(&relative, &Tree::read(&path)));
    }
    assert!(
        violations.is_empty(),
        "em or en dashes found at:\n  {}",
        violations.join("\n  ")
    );
}

#[test]
fn a_dash_is_reported_with_its_page_and_line() {
    assert_eq!(
        dashes("page.md", "one\ntwo \u{2014} three\n"),
        ["page.md:2"]
    );
    assert_eq!(dashes("page.md", "a \u{2013} b"), ["page.md:1"]);
    assert!(dashes("page.md", "a - b").is_empty());
}

/// Docs fill in later: a tree with no `docs/` folder holds no page, and that is no failure.
#[test]
fn a_folder_that_does_not_exist_yet_holds_no_page() {
    let root = tempfile::tempdir().unwrap();
    assert!(Tree::files(&root.path().join("docs"), "md", &SKIPPED).is_empty());
}

/// Maximum prose word count for the root README, excluding fenced code blocks.
const README_WORDS: usize = 650;

/// Guards that the root `README.md` stays concise, matching Bimetal's prose budget.
#[test]
fn the_readme_stays_short() {
    let root = Metadata::read().workspace_root;
    let text = Tree::read(&root.join("README.md"));
    let mut in_code = false;
    let mut words = 0;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        } else if !in_code {
            words += line.split_whitespace().count();
        }
    }
    assert!(
        words <= README_WORDS,
        "README.md has {words} words of prose (limit: {README_WORDS})"
    );
}
