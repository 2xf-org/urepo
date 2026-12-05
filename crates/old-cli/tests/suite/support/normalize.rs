//! What a command's output holds that differs between machines or runs, and
//! the placeholder each such value becomes before a golden compares it:
//!
//! - the temporary workspace folder becomes `$ROOT` and the temporary home
//!   `$HOME`, in their canonical form (`/private/var/folders/...` on macOS)
//!   and as given (`/var/folders/...`), the longer first;
//! - a measured duration becomes `<duration>`: in text the forms of
//!   `progress::duration` (`85ms`, `1.2s`, `3m04s`) as a whole word, and in
//!   JSON the numbers of `"milliseconds"` and of a record's `"seconds"`.
//!   Where a table pads that word to its column, the padding becomes the
//!   two-space gap, and so does the padding after the `time` header;
//! - the wall-clock time a record finished, in RFC 3339
//!   (`2026-01-01T00:00:00Z`), becomes `<time>`;
//! - a task's key becomes `<key>`, since it hashes the platform of the
//!   machine: the `"key"` and `"previous"` fields of JSON and the `key` row of
//!   `urepo task why`. Other hashes (inputs, outputs, logs) stay;
//! - the runner of a record (`macos-aarch64-10cpu`) becomes `<runner>`;
//! - the version of `urepo` becomes `<version>` after `urepo ` in text and in the
//!   `"urepo"` field of a record, but not where a view echoes the `urepo`
//!   key of a configuration;
//! - the size of the local store becomes `<size>`, since a record holds the
//!   duration and the runner, whose lengths vary.
//!
//! One more rule lives in `example.rs`, since it needs to know the case: the
//! standard error of a run whose tasks proceed in parallel is sorted line by
//! line, because each task reports there when it finishes.

use std::cmp::Reverse;
use std::path::Path;

/// The space between two columns of a table.
const GAP: &str = "  ";

/// The replacements for one copy of an example.
pub(crate) struct Normalizer {
    /// Each folder as text with its placeholder, the longest first.
    folders: Vec<(String, &'static str)>,
}

impl Normalizer {
    /// The normalizer for a workspace at `root` with its home at `home`.
    pub(crate) fn new(root: &Path, home: &Path) -> Self {
        let mut folders = Vec::new();
        for (folder, placeholder) in [(root, "$ROOT"), (home, "$HOME")] {
            let canonical = folder.canonicalize().expect("the folder exists");
            for form in [canonical.as_path(), folder] {
                let display = form.display().to_string();
                let stripped = display.strip_prefix(r"\\?\").map(str::to_owned);
                for raw in std::iter::once(display).chain(stripped) {
                    let json_escaped = raw.replace('\\', r"\\");
                    if json_escaped != raw {
                        folders.push((json_escaped, placeholder));
                    }
                    folders.push((raw, placeholder));
                }
            }
        }
        folders.sort_by_key(|(text, _)| Reverse(text.len()));
        folders.dedup();
        Self { folders }
    }

    /// `text` with every value of the list at the top of this file replaced.
    pub(crate) fn apply(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for (folder, placeholder) in &self.folders {
            text = text.replace(folder.as_str(), placeholder);
        }
        text = normalize_placeholder_separators(&text);
        let mut record_indent: Option<usize> = None;
        let mut out = String::with_capacity(text.len());
        for raw in text.split_inclusive('\n') {
            let trimmed = raw.trim_start();
            let indent = raw.len() - trimmed.len();
            if record_indent.is_none()
                && (trimmed.starts_with("\"record\": {") || trimmed.starts_with("\"failure\": {"))
            {
                record_indent = Some(indent);
            } else if record_indent == Some(indent) && trimmed.starts_with('}') {
                record_indent = None;
            }
            out.push_str(&line(raw, record_indent.is_some()));
        }
        out
    }
}

fn line(line: &str, in_record: bool) -> String {
    let (body, end) = match line.strip_suffix('\n') {
        Some(body) => (body, "\n"),
        None => (line, ""),
    };
    let body = json_field(body, in_record).unwrap_or_else(|| text_line(body));
    format!("{body}{end}")
}

/// A line of pretty JSON whose field holds a value of the list, or `None`.
fn json_field(line: &str, in_record: bool) -> Option<String> {
    let indent = &line[..line.len() - line.trim_start().len()];
    let (field, rest) = line.trim_start().strip_prefix('"')?.split_once("\": ")?;
    let (value, comma) = match rest.strip_suffix(',') {
        Some(value) => (value, ","),
        None => (rest, ""),
    };
    let string = value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'));
    let replaced = match (field, string) {
        ("key" | "previous", Some(hash)) if is_hash(hash) => "\"<key>\"",
        ("milliseconds", None) if is_digits(value) => "<duration>",
        ("seconds", None) if is_seconds(value) => "<duration>",
        ("finished", Some(time)) if is_time(time) => "\"<time>\"",
        ("runner", Some(runner)) if is_runner(runner) => "\"<runner>\"",
        ("urepo", Some(env!("CARGO_PKG_VERSION"))) if in_record => "\"<version>\"",
        ("bytes", Some(_)) => "\"<size>\"",
        _ => return None,
    };
    Some(format!("{indent}\"{field}\": {replaced}{comma}"))
}

/// A line of text, word by word.
fn text_line(line: &str) -> String {
    let label = line.split(' ').next().unwrap_or_default();
    let mut words: Vec<(String, String)> = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let word_end = rest.find(' ').unwrap_or(rest.len());
        let (word, after) = rest.split_at(word_end);
        let space_end = after.find(|c: char| c != ' ').unwrap_or(after.len());
        let (space, after) = after.split_at(space_end);
        words.push((word.to_owned(), space.to_owned()));
        rest = after;
    }
    let mut text = String::new();
    for (index, (word, space)) in words.iter().enumerate() {
        let (word, padded) = match word.as_str() {
            "time" if label == "task" => ("time".to_owned(), true),
            word if is_duration(word) => ("<duration>".to_owned(), true),
            word if is_runner(word) => ("<runner>".to_owned(), false),
            word if (is_hash(word) || is_short_hash(word)) && label == "key" && index == 1 => {
                ("<key>".to_owned(), false)
            }
            _ if label == "size" && index == 1 => ("<size>".to_owned(), false),
            word if index > 0
                && words[index - 1].0 == "urepo"
                && words[index - 1].1 == " "
                && is_version(word) =>
            {
                (
                    word.replacen(env!("CARGO_PKG_VERSION"), "<version>", 1),
                    false,
                )
            }
            word => (word.to_owned(), false),
        };
        text.push_str(&word);
        let last = index + 1 == words.len();
        if padded && space.len() > 1 && !last {
            text.push_str(GAP);
        } else {
            text.push_str(space);
        }
    }
    text
}

/// `85ms`, `1.2s` or `3m04s`, as `progress::duration` writes them.
fn is_duration(word: &str) -> bool {
    if let Some(digits) = word.strip_suffix("ms") {
        return is_digits(digits);
    }
    let Some(number) = word.strip_suffix('s') else {
        return false;
    };
    if let Some((whole, tenth)) = number.split_once('.') {
        return is_digits(whole) && tenth.len() == 1 && is_digits(tenth);
    }
    number.split_once('m').is_some_and(|(minutes, seconds)| {
        is_digits(minutes) && seconds.len() == 2 && is_digits(seconds)
    })
}

/// The seconds of a record: a decimal number.
fn is_seconds(value: &str) -> bool {
    value
        .split_once('.')
        .is_some_and(|(whole, fraction)| is_digits(whole) && is_digits(fraction))
}

/// `2026-01-01T00:00:00Z`.
fn is_time(word: &str) -> bool {
    let shape = "dddd-dd-ddTdd:dd:ddZ";
    word.len() == shape.len()
        && word
            .chars()
            .zip(shape.chars())
            .all(|(character, expected)| {
                if expected == 'd' {
                    character.is_ascii_digit()
                } else {
                    character == expected
                }
            })
}

/// `<os>-<processor>-<count>cpu`, the runner of a record.
fn is_runner(word: &str) -> bool {
    let Some((platform, count)) = word.rsplit_once('-') else {
        return false;
    };
    let known = ["linux", "macos", "windows"].iter().any(|os| {
        ["x86_64", "aarch64"]
            .iter()
            .any(|processor| platform == format!("{os}-{processor}"))
    });
    known && count.strip_suffix("cpu").is_some_and(is_digits)
}

/// The version of `urepo`, perhaps followed by punctuation that ends a clause.
fn is_version(word: &str) -> bool {
    word.strip_prefix(env!("CARGO_PKG_VERSION"))
        .is_some_and(|rest| rest.chars().all(|character| ",.;:)".contains(character)))
}

/// `b3:` and 64 hexadecimal digits.
fn is_hash(word: &str) -> bool {
    word.strip_prefix("b3:").is_some_and(|hex| {
        hex.len() == 64 && hex.chars().all(|character| character.is_ascii_hexdigit())
    })
}

/// 7 hexadecimal digits, as text output prints a shortened BLAKE3 hash.
fn is_short_hash(word: &str) -> bool {
    word.len() == 7 && word.chars().all(|character| character.is_ascii_hexdigit())
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|character| character.is_ascii_digit())
}

/// Converts Windows path separators (`\` or JSON-escaped `\\`) inside a path
/// rooted at `$ROOT` or `$HOME` into `/`, so Windows transcripts match the
/// committed goldens.
fn normalize_placeholder_separators(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let next = ["$ROOT", "$HOME"]
            .into_iter()
            .filter_map(|tag| rest.find(tag).map(|index| (index, tag)))
            .min_by_key(|(index, _)| *index);
        let Some((index, tag)) = next else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..index]);
        out.push_str(tag);
        let after = &rest[index + tag.len()..];
        let path_end = after
            .find(|character: char| character.is_whitespace() || matches!(character, '"' | ':'))
            .unwrap_or(after.len());
        let (path, tail) = after.split_at(path_end);
        let mut chars = path.chars().peekable();
        while let Some(character) = chars.next() {
            if character == '\\' {
                if chars.peek() == Some(&'\\') {
                    chars.next();
                }
                out.push('/');
            } else {
                out.push(character);
            }
        }
        rest = tail;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION: &str = env!("CARGO_PKG_VERSION");

    #[test]
    fn a_duration_in_a_table_keeps_the_gap_to_the_next_column() {
        let header = "task        state   time   why";
        let row = "tally:lint  failed  102ms  exited with status 1";
        assert_eq!(text_line(header), "task        state   time  why");
        assert_eq!(
            text_line(row),
            "tally:lint  failed  <duration>  exited with status 1"
        );
        assert_eq!(
            text_line("lib:build  ran  1.2s"),
            "lib:build  ran  <duration>"
        );
        assert_eq!(text_line("ran in 3m04s on"), "ran in <duration> on");
    }

    #[test]
    fn only_the_forms_urepo_prints_are_durations() {
        for word in ["85ms", "1.2s", "3m04s"] {
            assert!(is_duration(word), "{word}");
        }
        for word in ["ms", "1.25s", "3m4s", "1.5KB", VERSION, "10"] {
            assert!(!is_duration(word), "{word}");
        }
    }

    #[test]
    fn a_record_loses_what_the_machine_and_the_clock_put_in_it() {
        let record = format!("record  ran in 8ms on macos-aarch64-10cpu with urepo {VERSION}");
        assert_eq!(
            text_line(&record),
            "record  ran in <duration> on <runner> with urepo <version>"
        );
        let fields = [
            (
                "\"finished\": \"2026-12-02T00:35:08Z\"",
                "\"finished\": \"<time>\"",
            ),
            ("\"seconds\": 0.008,", "\"seconds\": <duration>,"),
            (
                "\"runner\": \"linux-x86_64-2cpu\",",
                "\"runner\": \"<runner>\",",
            ),
        ];
        for (field, normalized) in fields {
            assert_eq!(json_field(field, true).as_deref(), Some(normalized));
        }
        assert_eq!(
            json_field(&format!("    \"urepo\": \"{VERSION}\","), true).as_deref(),
            Some("    \"urepo\": \"<version>\",")
        );
    }

    #[test]
    fn the_version_a_configuration_names_stays() {
        let row = format!("urepo      {VERSION}");
        assert_eq!(text_line(&row), row);
        assert_eq!(
            json_field(&format!("  \"urepo\": \"{VERSION}\","), false),
            None
        );
        assert_eq!(
            text_line(&format!("does not pin urepo {VERSION}; nothing reads")),
            "does not pin urepo <version>; nothing reads"
        );
    }

    #[test]
    fn windows_paths_under_placeholders_use_forward_slashes() {
        assert_eq!(
            normalize_placeholder_separators(r"local     $HOME\.urepo\store"),
            "local     $HOME/.urepo/store"
        );
        assert_eq!(
            normalize_placeholder_separators(r#"  "folder": "$HOME\\.urepo\\store","#),
            r#"  "folder": "$HOME/.urepo/store","#
        );
        assert_eq!(
            normalize_placeholder_separators(r"error: $ROOT\.urepo/urepo.toml:12: bad"),
            "error: $ROOT/.urepo/urepo.toml:12: bad"
        );
    }
}
