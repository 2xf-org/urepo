//! Enforces the documentation rules of `AGENTS.md` that a program can check:
//! - Over every Markdown page outside `.claude`, `target` and `.git`, each relative inline link
//!   leads to a file and each anchor leads to a heading of its page.
//! - In the pages for a user, `README.md` and the pages below `docs/`, each `text` block that
//!   starts with `$ ` is a golden file of the commands, and the prose holds no word of the old
//!   design, no inside word, no dash, and no contraction.
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "these tests build pages on a real disk"
)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use urepo_policies::{Metadata, Page, Tree};

/// Folders that hold no page of ours.
const SKIPPED: [&str; 3] = [".claude", "target", ".git"];

/// The folder of the golden files of the commands, from the workspace root.
const GOLDEN: &str = "crates/cli/tests/contract/golden";

/// The words that no page for a user holds: the words of the old design and the inside words
/// about how the cache works, each with the one page that can hold it, if any. Pulumi names its
/// own stacks. `key` is not here: it names a key of `urepo.toml`.
const BANNED: [(&str, Option<&str>); 10] = [
    ("store", None),
    ("stack", Some("docs/guides/pulumi.md")),
    ("release", None),
    ("current", None),
    ("stale", None),
    ("exec", None),
    ("activate", None),
    ("hash", None),
    ("blob", None),
    ("digest", None),
];

/// The pages for a user: `README.md` and every page below `docs/`.
fn user_pages(root: &Path) -> Vec<PathBuf> {
    let mut pages = vec![root.join("README.md")];
    pages.extend(Tree::files(&root.join("docs"), "md", &SKIPPED));
    pages
}

/// The text of each golden file below `folder`.
fn goldens(folder: &Path) -> BTreeSet<String> {
    Tree::files(folder, "txt", &[])
        .iter()
        .map(|path| Tree::read(path))
        .collect()
}

/// One line for each `text` block of `page` that shows a command and is no golden file.
fn outputs_without_a_golden_file(
    name: &str,
    page: &Page,
    goldens: &BTreeSet<String>,
) -> Vec<String> {
    page.blocks("text")
        .into_iter()
        .filter(|(_, body)| body.starts_with("$ ") && !goldens.contains(body))
        .map(|(line, body)| {
            let command = body.lines().next().unwrap_or_default();
            format!("{name}:{line}: {command} (no golden file has this output)")
        })
        .collect()
}

/// One line for each banned word, dash, and contraction of `page`, at `name` from the root.
fn wrong_words(name: &str, page: &Page, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for word in page.words() {
        let stem = word.strip_suffix('s').unwrap_or(&word);
        let banned = BANNED.iter().any(|(banned, allowed)| {
            (word == *banned || stem == *banned) && *allowed != Some(name)
        });
        if banned {
            found.push(format!(
                "{name}: {word} (a word of the old design or an inside word)"
            ));
        }
    }
    if text.contains(['\u{2014}', '\u{2013}']) {
        found.push(format!("{name}: an em or en dash"));
    }
    if page
        .words()
        .windows(2)
        .any(|pair| pair[0].ends_with('n') && pair[1] == "t")
    {
        found.push(format!("{name}: a contraction"));
    }
    found
}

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

/// Guards against an output in the docs that the commands do not print.
#[test]
fn every_command_output_in_the_docs_is_a_golden_file() {
    let root = Metadata::read().workspace_root;
    let goldens = goldens(&root.join(GOLDEN));
    assert!(!goldens.is_empty(), "{GOLDEN} holds the golden files");
    let mut violations = Vec::new();
    for path in user_pages(&root) {
        let name = name(&root, &path);
        violations.extend(outputs_without_a_golden_file(
            &name,
            &Page::read(&path),
            &goldens,
        ));
    }
    assert!(
        violations.is_empty(),
        "outputs that no command prints:\n  {}",
        violations.join("\n  ")
    );
}

/// Guards the words of the pages for a user.
#[test]
fn the_docs_use_the_words_of_the_design() {
    let root = Metadata::read().workspace_root;
    let mut violations = Vec::new();
    for path in user_pages(&root) {
        let text = Tree::read(&path);
        let page = Page::new(path.clone(), text.clone());
        violations.extend(wrong_words(&name(&root, &path), &page, &text));
    }
    assert!(
        violations.is_empty(),
        "words that the docs do not use:\n  {}",
        violations.join("\n  ")
    );
}

/// The path of `path` from `root`, with `/` between folders.
fn name(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .expect("a page is below the root")
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn an_output_that_is_no_golden_file_is_rejected() {
    let goldens = BTreeSet::from(["$ urepo check\nok\n".to_owned()]);
    let page = Page::new(
        PathBuf::from("docs/page.md"),
        "# Page\n\n```text\n$ urepo check\nok\n```\n\n```text\n$ urepo check\nfine\n```\n\n```sh\n$ urepo list\n```\n\n```text\nacme/\n```\n".to_owned(),
    );
    assert_eq!(
        outputs_without_a_golden_file("docs/page.md", &page, &goldens),
        ["docs/page.md:8: $ urepo check (no golden file has this output)"]
    );
}

#[test]
fn a_word_of_the_old_design_a_dash_and_a_contraction_are_rejected() {
    let text = "# Page\n\nThe stores keep a release. It isn't fast \u{2014} or slow.\n\n`release` and [x](releases.md)\n\n```text\nstale\n```\n";
    let page = Page::new(PathBuf::from("docs/page.md"), text.to_owned());
    assert_eq!(
        wrong_words("docs/page.md", &page, text),
        [
            "docs/page.md: stores (a word of the old design or an inside word)",
            "docs/page.md: release (a word of the old design or an inside word)",
            "docs/page.md: an em or en dash",
            "docs/page.md: a contraction",
        ]
    );
}

#[test]
fn a_banned_word_passes_on_the_page_that_can_hold_it() {
    let text = "# Pulumi\n\nThe stack of each environment.\n";
    let page = Page::new(PathBuf::from("docs/guides/pulumi.md"), text.to_owned());
    assert!(wrong_words("docs/guides/pulumi.md", &page, text).is_empty());
    assert_eq!(wrong_words("docs/page.md", &page, text).len(), 1);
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

/// Docs fill in later: a tree with no `docs/` folder holds no page, and that is no failure.
#[test]
fn a_folder_that_does_not_exist_yet_holds_no_page() {
    let root = tempfile::tempdir().unwrap();
    assert!(Tree::files(&root.path().join("docs"), "md", &SKIPPED).is_empty());
}
