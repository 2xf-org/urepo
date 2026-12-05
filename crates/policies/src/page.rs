//! The documentation rule: every relative link of a Markdown page leads to a file, and every
//! anchor leads to a heading of its page.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::tree::Tree;

/// A Markdown page.
#[derive(Debug)]
pub struct Page {
    path: PathBuf,
    text: String,
}

impl Page {
    /// The page at `path` with the given `text`.
    #[must_use]
    pub fn new(path: PathBuf, text: String) -> Self {
        Self { path, text }
    }

    /// The page read from `path`.
    ///
    /// # Panics
    ///
    /// If the file cannot be read.
    #[must_use]
    pub fn read(path: &Path) -> Self {
        Self::new(path.to_path_buf(), Tree::read(path))
    }

    /// The anchors GitHub gives the headings of the page. It takes the text a heading shows,
    /// lowercases it, drops every character but letters, digits, spaces, hyphens and
    /// underscores, turns spaces into hyphens, and appends `-1`, `-2` and so on to an anchor
    /// that is already taken.
    #[must_use]
    pub fn anchors(&self) -> BTreeSet<String> {
        let mut taken: BTreeMap<String, usize> = BTreeMap::new();
        let mut found = BTreeSet::new();
        for line in prose(&self.text) {
            let Some(heading) = heading(line) else {
                continue;
            };
            let slug: String = rendered(heading)
                .to_lowercase()
                .chars()
                .filter(|letter| letter.is_alphanumeric() || matches!(letter, ' ' | '-' | '_'))
                .map(|letter| if letter == ' ' { '-' } else { letter })
                .collect();
            let count = taken.entry(slug.clone()).or_default();
            let anchor = if *count == 0 {
                slug
            } else {
                format!("{slug}-{count}")
            };
            *count += 1;
            found.insert(anchor);
        }
        found
    }

    /// The targets of the inline links in the prose of the page, without their titles, leaving
    /// out inline code. Reference-style links (`[text][label]`) and HTML `href` attributes are
    /// not read.
    #[must_use]
    pub fn links(&self) -> Vec<String> {
        let mut found = Vec::new();
        for line in prose(&self.text) {
            let line = without_code(line);
            for piece in line.split("](").skip(1) {
                let Some(end) = piece.find(')') else {
                    continue;
                };
                if let Some(target) = piece[..end].split_whitespace().next() {
                    found.push(target.to_owned());
                }
            }
        }
        found
    }

    /// The fenced code blocks of the page whose info string is `language`, each as the number
    /// of the line that opens it and its text, with a newline after every line.
    #[must_use]
    pub fn blocks(&self, language: &str) -> Vec<(usize, String)> {
        let mut found = Vec::new();
        let mut open: Option<(usize, bool, String)> = None;
        for (index, line) in self.text.lines().enumerate() {
            let trimmed = line.trim_start();
            let fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
            match open.take() {
                None if fence => {
                    let info = trimmed.trim_start_matches(['`', '~']).trim();
                    open = Some((index + 1, info == language, String::new()));
                }
                None => {}
                Some((start, wanted, body)) if fence => {
                    if wanted {
                        found.push((start, body));
                    }
                }
                Some((start, wanted, mut body)) => {
                    body.push_str(line);
                    body.push('\n');
                    open = Some((start, wanted, body));
                }
            }
        }
        found
    }

    /// The words of the prose of the page, in lower case: the text outside code blocks, inline
    /// code, and link targets, split at each character that is not a letter.
    #[must_use]
    pub fn words(&self) -> Vec<String> {
        prose(&self.text)
            .into_iter()
            .flat_map(|line| {
                rendered(&without_code(line))
                    .split(|letter: char| !letter.is_alphabetic())
                    .filter(|word| !word.is_empty())
                    .map(str::to_lowercase)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// One line for each link that is not a URI and leads nowhere, as `path: target (reason)`.
    /// A target starting with `/` starts at `root`, the workspace root.
    ///
    /// # Panics
    ///
    /// If a Markdown page that a link names cannot be read.
    #[must_use]
    pub fn broken_links(&self, root: &Path) -> Vec<String> {
        self.links()
            .into_iter()
            .filter(|target| !has_scheme(target))
            .filter_map(|target| {
                self.problem(root, &target)
                    .map(|reason| format!("{}: {target} ({reason})", self.path.display()))
            })
            .collect()
    }

    /// Why `target`, linked from this page, leads nowhere, or `None` when it leads somewhere.
    fn problem(&self, root: &Path, target: &str) -> Option<&'static str> {
        let (file, anchor) = target.split_once('#').unwrap_or((target, ""));
        let file = file.split_once('?').map_or(file, |(path, _)| path);
        let destination = if file.is_empty() {
            self.path.clone()
        } else if let Some(absolute) = file.strip_prefix('/') {
            root.join(absolute)
        } else {
            self.path
                .parent()
                .expect("a page is in a folder")
                .join(file)
        };
        if !destination.exists() {
            Some("no such file")
        } else if anchor.is_empty() {
            None
        } else if destination.is_dir() {
            Some("an anchor on a folder")
        } else if destination.extension().is_some_and(|ext| ext == "md") {
            let anchors = if destination == self.path {
                self.anchors()
            } else {
                Self::read(&destination).anchors()
            };
            (!anchors.contains(anchor)).then_some("no heading has this anchor")
        } else if destination.extension().is_none() {
            Some("an anchor on a file without an extension")
        } else {
            // A file such as a PDF keeps its own anchors.
            None
        }
    }
}

/// The lines of `text` outside fenced code blocks.
fn prose(text: &str) -> Vec<&str> {
    let mut open = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            open = !open;
        } else if !open {
            lines.push(line);
        }
    }
    lines
}

/// The length of the run of backticks at the start of `text`.
fn ticks(text: &str) -> usize {
    text.len() - text.trim_start_matches('`').len()
}

/// Where in `text` a run of exactly `count` backticks starts.
fn closing_ticks(text: &str, count: usize) -> Option<usize> {
    let mut offset = 0;
    while let Some(start) = text[offset..].find('`') {
        let at = offset + start;
        let run = ticks(&text[at..]);
        if run == count {
            return Some(at);
        }
        offset = at + run;
    }
    None
}

/// `line` without its inline code spans. A run of backticks with no closing run stays as text.
fn without_code(line: &str) -> String {
    let mut text = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        text.push_str(&rest[..start]);
        let count = ticks(&rest[start..]);
        let body = &rest[start + count..];
        if let Some(end) = closing_ticks(body, count) {
            rest = &body[end + count..];
        } else {
            text.push_str(&rest[start..start + count]);
            rest = body;
        }
    }
    text.push_str(rest);
    text
}

/// `text` with each inline link `[label](target)` replaced by its label, as the page shows it.
fn rendered(text: &str) -> String {
    let mut shown = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some(middle) = rest[open..].find("](").map(|at| open + at) else {
            break;
        };
        let Some(close) = rest[middle..].find(')').map(|at| middle + at) else {
            break;
        };
        shown.push_str(&rest[..open]);
        shown.push_str(&rest[open + 1..middle]);
        rest = &rest[close + 1..];
    }
    shown.push_str(rest);
    shown
}

/// The text of `line` if it is a heading, without a closing run of `#` such as `## Title ##`.
fn heading(line: &str) -> Option<&str> {
    let text = line.trim_start_matches('#');
    let level = line.len() - text.len();
    if !(1..=6).contains(&level) || !text.starts_with(' ') {
        return None;
    }
    let text = text.trim();
    let open = text.trim_end_matches('#');
    if open.len() < text.len() && (open.is_empty() || open.ends_with(' ')) {
        Some(open.trim_end())
    } else {
        Some(text)
    }
}

/// Whether `target` starts with a URI scheme, such as `https:`, `mailto:` or `tel:`.
fn has_scheme(target: &str) -> bool {
    let Some((scheme, _)) = target.split_once(':') else {
        return false;
    };
    scheme.starts_with(|letter: char| letter.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '+' | '-' | '.'))
}
