//! Golden files: a contract written down as plain text beside its tests,
//! compared byte for byte.
//!
//! A golden holds LF line endings only, and nothing that differs between
//! machines or runs: no absolute path of the machine, no wall-clock time, no
//! duration that was measured. In the core every case runs in the simulator,
//! whose root (`/work`), home (`/home/user`), clock (from
//! 2026-01-01T00:00:00Z), platform and random numbers are fixed by the case,
//! so nothing needs normalizing there. The command's cases replace those
//! values before they compare; `normalize.rs` beside them says how.
//!
//! `UREPO_BLESS=1` writes every golden a test compares instead of
//! comparing it. Blessing changes a contract: the step that does it says why.
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "goldens are files on a real disk, and `UREPO_BLESS` is read from the real environment"
)]

use std::path::Path;
use std::{env, fs};

/// Compares `actual` with `tests/suite/contracts/golden/<name>` of this crate, byte
/// for byte, or writes it there when `UREPO_BLESS=1`.
///
/// # Panics
///
/// When they differ, with the first differing line, the lines around it,
/// the file and the command that regenerates it; and when `actual` holds a
/// carriage return.
pub(crate) fn assert_golden(name: &str, actual: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/suite/contracts/golden")
        .join(name);
    if env::var("UREPO_BLESS").as_deref() == Ok("1") {
        bless(&path, actual);
    } else {
        compare(&path, actual);
    }
}

/// The command that regenerates the goldens of this crate.
fn bless_command() -> String {
    format!(
        "UREPO_BLESS=1 cargo test -p {} --test suite contracts::",
        env!("CARGO_PKG_NAME")
    )
}

fn bless(path: &Path, actual: &str) {
    assert!(
        !actual.contains('\r'),
        "a golden has LF line endings only: {}",
        path.display()
    );
    let folder = path.parent().expect("a golden lives in a folder");
    fs::create_dir_all(folder).expect("the golden folder can be created");
    fs::write(path, actual).expect("the golden can be written");
}

/// Panics unless the file at `path` holds exactly `actual`.
fn compare(path: &Path, actual: &str) {
    assert!(
        !actual.contains('\r'),
        "a golden has LF line endings only, and this text has a carriage return: {}",
        path.display()
    );
    let Ok(expected) = fs::read_to_string(path) else {
        panic!(
            "the golden {} does not exist; write it with `{}`",
            path.display(),
            bless_command()
        );
    };
    let normalized = if cfg!(windows) {
        normalize_simulated_paths(actual)
    } else {
        actual.to_owned()
    };
    if let Some(difference) = difference(&expected, &normalized) {
        panic!(
            "the golden {} differs from what the code produces now.\n{difference}\
             If the change is deliberate, regenerate it with `{}` and say why in the report.",
            path.display(),
            bless_command()
        );
    }
}

/// Converts Windows host separators (`\` or JSON-escaped `\\`) inserted by
/// `Path::join` inside simulated POSIX paths (`/home`, `/work`, `/w`, `/new`,
/// `/old`, `/a`) back to `/` so simulator goldens match on Windows hosts.
fn normalize_simulated_paths(text: &str) -> String {
    const ROOTS: [&str; 6] = ["/home", "/work", "/w", "/new", "/old", "/a"];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let next = ROOTS
            .into_iter()
            .filter_map(|root| {
                let mut offset = 0;
                while let Some(pos) = rest[offset..].find(root) {
                    let start = offset + pos;
                    let after = &rest[start + root.len()..];
                    let boundary_before = start == 0
                        || rest[..start].chars().next_back().is_some_and(|ch| {
                            ch.is_whitespace() || matches!(ch, '"' | '\'' | '=' | ':' | '(' | '[')
                        });
                    let followed_by_sep = after.starts_with('/') || after.starts_with('\\');
                    if boundary_before && followed_by_sep {
                        return Some((start, root));
                    }
                    offset = start + root.len();
                }
                None
            })
            .min_by_key(|(index, _)| *index);
        let Some((index, root)) = next else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..index]);
        out.push_str(root);
        let after = &rest[index + root.len()..];
        let path_end = after
            .find(|ch: char| {
                ch.is_whitespace() || matches!(ch, '"' | '\'' | ':' | ',' | ';' | ')' | ']')
            })
            .unwrap_or(after.len());
        let (segment, tail) = after.split_at(path_end);
        let mut chars = segment.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if chars.peek() == Some(&'\\') {
                    chars.next();
                }
                out.push('/');
            } else {
                out.push(ch);
            }
        }
        rest = tail;
    }
    out
}

/// How `actual` differs from `expected`: the first line that differs, with
/// three lines of context on each side, or `None` when they are equal.
fn difference(expected: &str, actual: &str) -> Option<String> {
    if expected == actual {
        return None;
    }
    let old: Vec<&str> = expected.split('\n').collect();
    let new: Vec<&str> = actual.split('\n').collect();
    let first = old
        .iter()
        .zip(&new)
        .position(|(left, right)| left != right)
        .unwrap_or_else(|| old.len().min(new.len()));
    let start = first.saturating_sub(3);
    let mut text = format!("first difference at line {}:\n", first + 1);
    for (index, line) in old.iter().enumerate().take(first).skip(start) {
        text.push_str(&format!("  {:>5} | {line}\n", index + 1));
    }
    let shown = |lines: &[&str], sign: char, text: &mut String| {
        for (index, line) in lines.iter().enumerate().skip(first).take(4) {
            text.push_str(&format!("{sign} {:>5} | {line}\n", index + 1));
        }
        if lines.len() <= first {
            text.push_str(&format!("{sign}       | (end of text)\n"));
        }
    };
    shown(&old, '-', &mut text);
    shown(&new, '+', &mut text);
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_texts_have_no_difference() {
        assert_eq!(difference("a\nb\n", "a\nb\n"), None);
    }

    #[test]
    fn a_difference_names_the_first_differing_line_with_context() {
        let expected = "one\ntwo\nthree\nfour\nfive\nsix\n";
        let actual = "one\ntwo\nthree\nfour\nFIVE\nsix\n";
        let text = difference(expected, actual).expect("they differ");
        assert!(text.starts_with("first difference at line 5:\n"), "{text}");
        assert!(text.contains("      2 | two\n"), "{text}");
        assert!(text.contains("      4 | four\n"), "{text}");
        assert!(
            !text.contains("| one"),
            "three lines of context, not four: {text}"
        );
        assert!(text.contains("-     5 | five\n"), "{text}");
        assert!(text.contains("+     5 | FIVE\n"), "{text}");
    }

    #[test]
    fn a_shorter_text_says_where_it_ends() {
        let text = difference("a\nb", "a").expect("they differ");
        assert!(text.contains("+       | (end of text)"), "{text}");
    }

    #[test]
    #[should_panic(expected = "regenerate it with `UREPO_BLESS=1 cargo test -p")]
    fn a_planted_mismatch_fails_with_the_file_and_the_command() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let path = folder.path().join("planted.txt");
        fs::write(&path, "the contract\nas it was\n").expect("the planted golden");
        compare(&path, "the contract\nas it is now\n");
    }

    #[test]
    #[should_panic(expected = "carriage return")]
    fn a_carriage_return_is_refused() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let path = folder.path().join("planted.txt");
        fs::write(&path, "a\r\n").expect("the planted golden");
        compare(&path, "a\r\n");
    }

    #[test]
    fn windows_simulated_paths_normalize_backslashes_without_touching_escapes() {
        assert_eq!(
            normalize_simulated_paths(r#"  "folder": "/home/user\\.urepo\\store","#),
            r#"  "folder": "/home/user/.urepo/store","#
        );
        assert_eq!(
            normalize_simulated_paths(r"PATH=/home/user\.cargo\bin:/usr/local/bin"),
            "PATH=/home/user/.cargo/bin:/usr/local/bin"
        );
        assert_eq!(
            normalize_simulated_paths(
                r#"  "comment": "line1\nline2", "path": "/work\\.urepo/urepo.toml""#
            ),
            r#"  "comment": "line1\nline2", "path": "/work/.urepo/urepo.toml""#
        );
    }
}
