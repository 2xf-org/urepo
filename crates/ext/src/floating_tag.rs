//! Detecting unpinned Dockerfile base images that a task key cannot vouch for.
//!
//! A tag such as `python:3.12` names whatever the registry serves today, so
//! an image built from it changes while its key stays the same. Only
//! `name@sha256:...` makes the key mean something. [`floating_tags`] reads
//! the `FROM` lines of one Dockerfile and reports every base image that is
//! not pinned.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display};

use urepo_core::config::{ProblemKind, ProblemView};

/// A base image that a Dockerfile does not pin by digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FloatingTag {
    /// The Dockerfile, as the caller named it.
    pub(crate) path: String,
    /// The line of its `FROM`, from 1; the first line of an instruction that
    /// continues over several.
    pub(crate) line: usize,
    /// The image as written after `FROM`, before any `ARG` is substituted.
    pub(crate) image: String,
    /// Why the key cannot rely on it.
    pub(crate) reason: FloatingReason,
}

/// Why a base image is not pinned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FloatingReason {
    /// Neither a tag nor a digest: Docker pulls `latest`.
    NoTag,
    /// A tag, which the registry may move.
    Tag {
        /// The tag, without the `:`.
        tag: String,
    },
    /// A digest that is not `sha256:` and 64 hex digits, or `sha512:` and 128.
    InvalidDigest {
        /// The text after the `@`.
        digest: String,
    },
    /// The image is built from an `ARG` that has no default, so its value
    /// arrives with `--build-arg`, which no key covers.
    UnresolvedArgument {
        /// The argument's name.
        name: String,
    },
}

impl Display for FloatingReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoTag => {
                formatter.write_str("it has no tag and no digest, so Docker pulls latest")
            }
            Self::Tag { tag } => write!(formatter, "the tag {tag} can move"),
            Self::InvalidDigest { digest } => {
                write!(formatter, "{digest} is not a sha256 or sha512 digest")
            }
            Self::UnresolvedArgument { name } => write!(
                formatter,
                "ARG {name} has no default, so the image comes from --build-arg, which no key covers"
            ),
        }
    }
}

impl From<&FloatingTag> for ProblemView {
    fn from(tag: &FloatingTag) -> Self {
        Self {
            line: Some(tag.line),
            message: format!(
                "base image {} is not pinned by digest: {}",
                tag.image, tag.reason
            ),
            kind: ProblemKind::Invalid {
                key: "FROM".to_owned(),
                reason: tag.reason.to_string(),
            },
        }
    }
}

/// The base images of the Dockerfile `source`, named `path` in the result,
/// that are not pinned by digest, in the order of the file.
///
/// A `FROM` that names `scratch`, an earlier stage by its `AS` alias or its
/// index, or an image already pinned is not reported. An image written with
/// an `ARG` declared before the first `FROM` is judged by the argument's
/// default.
#[must_use]
pub(crate) fn floating_tags(path: &str, source: &str) -> Vec<FloatingTag> {
    let mut arguments: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut aliases: BTreeSet<String> = BTreeSet::new();
    let mut stages = 0_usize;
    let mut found = Vec::new();
    for (line, instruction) in instructions(source) {
        let (keyword, rest) = split_word(&instruction);
        if keyword.eq_ignore_ascii_case("ARG") && stages == 0 {
            for declaration in rest.split_whitespace() {
                let (name, default) = match declaration.split_once('=') {
                    Some((name, default)) => (name, Some(unquote(default).to_owned())),
                    None => (declaration, None),
                };
                arguments.insert(name.to_owned(), default);
            }
        } else if keyword.eq_ignore_ascii_case("FROM") {
            let mut words = rest
                .split_whitespace()
                .filter(|word| !word.starts_with("--"));
            let Some(written) = words.next() else {
                continue;
            };
            let alias = match (words.next(), words.next()) {
                (Some(keyword), Some(alias)) if keyword.eq_ignore_ascii_case("AS") => {
                    Some(alias.to_ascii_lowercase())
                }
                _ => None,
            };
            if let Some(reason) = judge(written, &arguments, &aliases, stages) {
                found.push(FloatingTag {
                    path: path.to_owned(),
                    line,
                    image: written.to_owned(),
                    reason,
                });
            }
            stages += 1;
            aliases.extend(alias);
        }
    }
    found
}

/// Why `written`, the image of a `FROM`, is floating, or `None` when it is
/// pinned or is not an image at all.
fn judge(
    written: &str,
    arguments: &BTreeMap<String, Option<String>>,
    aliases: &BTreeSet<String>,
    stages: usize,
) -> Option<FloatingReason> {
    if is_stage(written, aliases, stages) {
        return None;
    }
    let image = match substitute(written, arguments) {
        Ok(image) => image,
        Err(name) => return Some(FloatingReason::UnresolvedArgument { name }),
    };
    if image.eq_ignore_ascii_case("scratch") || is_stage(&image, aliases, stages) {
        return None;
    }
    if let Some((_, digest)) = image.split_once('@') {
        return (!is_digest(digest)).then(|| FloatingReason::InvalidDigest {
            digest: digest.to_owned(),
        });
    }
    let last = image.rsplit('/').next().unwrap_or(&image);
    Some(match last.split_once(':') {
        Some((_, tag)) => FloatingReason::Tag {
            tag: tag.to_owned(),
        },
        None => FloatingReason::NoTag,
    })
}

/// Whether `name` refers to an earlier stage, by alias or by index.
fn is_stage(name: &str, aliases: &BTreeSet<String>, stages: usize) -> bool {
    aliases.contains(&name.to_ascii_lowercase())
        || name.parse::<usize>().is_ok_and(|index| index < stages)
}

/// Whether `digest` is `sha256:` and 64 hex digits, or `sha512:` and 128.
fn is_digest(digest: &str) -> bool {
    let length = match digest.split_once(':') {
        Some(("sha256", _)) => 64,
        Some(("sha512", _)) => 128,
        _ => return false,
    };
    digest.split_once(':').is_some_and(|(_, hex)| {
        hex.len() == length && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

/// `text` with each `$NAME`, `${NAME}`, `${NAME:-default}` and
/// `${NAME:+alternative}` replaced from `arguments`, or the name of the
/// argument that has no value.
fn substitute(text: &str, arguments: &BTreeMap<String, Option<String>>) -> Result<String, String> {
    let mut result = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('$') {
        result.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        let (expression, after) = if let Some(braced) = rest.strip_prefix('{') {
            match braced.split_once('}') {
                Some((inside, after)) => (inside, after),
                None => {
                    result.push_str("${");
                    rest = braced;
                    continue;
                }
            }
        } else {
            let end = rest
                .find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
                .unwrap_or(rest.len());
            rest.split_at(end)
        };
        result.push_str(&expand(expression, arguments)?);
        rest = after;
    }
    result.push_str(rest);
    Ok(result)
}

/// The value of one expression between the braces of `${...}`.
fn expand(
    expression: &str,
    arguments: &BTreeMap<String, Option<String>>,
) -> Result<String, String> {
    let split = expression.find([':', '-', '+']).unwrap_or(expression.len());
    let (name, modifier) = expression.split_at(split);
    let value = arguments
        .get(name)
        .and_then(Option::as_deref)
        .filter(|value| !value.is_empty() || !modifier.starts_with(':'));
    let (operator, operand) = match modifier.strip_prefix(':') {
        Some(rest) => (rest.chars().next(), rest.get(1..).unwrap_or("")),
        None => (modifier.chars().next(), modifier.get(1..).unwrap_or("")),
    };
    match (operator, value) {
        (Some('-'), Some(value)) | (None, Some(value)) => Ok(value.to_owned()),
        (Some('-'), None) => substitute(operand, arguments),
        (Some('+'), Some(_)) => substitute(operand, arguments),
        (Some('+'), None) => Ok(String::new()),
        _ => Err(name.to_owned()),
    }
}

/// The instructions of a Dockerfile with the line each starts on, joining
/// the lines that end with the escape character and dropping comments and
/// blank lines.
fn instructions(source: &str) -> Vec<(usize, String)> {
    let escape = escape_character(source);
    let mut found = Vec::new();
    let mut current: Option<(usize, String)> = None;
    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (continues, content) = match trimmed.strip_suffix(escape) {
            Some(content) => (true, content.trim_end()),
            None => (false, trimmed),
        };
        let (start, mut text) = current.take().unwrap_or((index + 1, String::new()));
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(content);
        if continues {
            current = Some((start, text));
        } else {
            found.push((start, text));
        }
    }
    found.extend(current);
    found
}

/// The escape character: a backtick when a `# escape=` directive at the top
/// of the file says so, else a backslash.
fn escape_character(source: &str) -> char {
    for line in source.lines() {
        let Some(comment) = line.trim().strip_prefix('#') else {
            break;
        };
        let Some((key, value)) = comment.split_once('=') else {
            break;
        };
        if key.trim().eq_ignore_ascii_case("escape") {
            return value.trim().chars().next().unwrap_or('\\');
        }
    }
    '\\'
}

/// The first word of `text` and what follows it.
fn split_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    match text.split_once(char::is_whitespace) {
        Some((word, rest)) => (word, rest.trim_start()),
        None => (text, ""),
    }
}

/// `text` without one pair of surrounding quotes.
fn unquote(text: &str) -> &str {
    for quote in ['"', '\''] {
        if let Some(inner) = text
            .strip_prefix(quote)
            .and_then(|inner| inner.strip_suffix(quote))
        {
            return inner;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn found(source: &str) -> Vec<(usize, String, FloatingReason)> {
        floating_tags("Dockerfile", source)
            .into_iter()
            .map(
                |FloatingTag {
                     line,
                     image,
                     reason,
                     ..
                 }| (line, image, reason),
            )
            .collect()
    }

    fn tag(text: &str) -> FloatingReason {
        FloatingReason::Tag {
            tag: text.to_owned(),
        }
    }

    #[test]
    fn an_image_pinned_by_digest_is_not_reported() {
        assert!(found(&format!("FROM rust@{DIGEST}\n")).is_empty());
    }

    #[test]
    fn a_tag_with_a_digest_is_pinned() {
        assert!(found(&format!("FROM rust:1.80@{DIGEST}\n")).is_empty());
    }

    #[test]
    fn a_tag_alone_floats_and_is_reported_with_its_line() {
        assert_eq!(
            found("# base\n\nFROM python:3.12-slim\n"),
            [(3, "python:3.12-slim".to_owned(), tag("3.12-slim"))]
        );
    }

    #[test]
    fn an_image_without_a_tag_floats_as_latest() {
        assert_eq!(
            found("FROM ubuntu\n"),
            [(1, "ubuntu".to_owned(), FloatingReason::NoTag)]
        );
    }

    #[test]
    fn a_registry_port_is_not_a_tag() {
        assert_eq!(
            found("FROM localhost:5000/app\n"),
            [(1, "localhost:5000/app".to_owned(), FloatingReason::NoTag)]
        );
        assert_eq!(
            found("FROM localhost:5000/app:2\n"),
            [(1, "localhost:5000/app:2".to_owned(), tag("2"))]
        );
    }

    #[test]
    fn a_malformed_digest_is_reported() {
        assert_eq!(
            found("FROM rust@sha256:abc\n"),
            [(
                1,
                "rust@sha256:abc".to_owned(),
                FloatingReason::InvalidDigest {
                    digest: "sha256:abc".to_owned()
                }
            )]
        );
    }

    #[test]
    fn scratch_is_not_an_image_to_pin() {
        assert!(found("FROM scratch\nFROM SCRATCH AS again\n").is_empty());
    }

    #[test]
    fn each_stage_of_a_multi_stage_build_is_judged_on_its_own_line() {
        let source = format!(
            "FROM rust:1.80 AS build\nRUN cargo build\n\nFROM debian@{DIGEST}\nCOPY --from=build /app /app\n\nFROM alpine:3 AS tools\n"
        );
        assert_eq!(
            found(&source),
            [
                (1, "rust:1.80".to_owned(), tag("1.80")),
                (7, "alpine:3".to_owned(), tag("3")),
            ]
        );
    }

    #[test]
    fn a_stage_that_starts_from_an_earlier_stage_is_not_reported() {
        let source =
            format!("FROM rust@{DIGEST} AS base\nFROM base AS build\nFROM BASE AS test\nFROM 0\n");
        assert!(found(&source).is_empty());
    }

    #[test]
    fn a_name_that_is_not_yet_a_stage_is_an_image() {
        assert_eq!(
            found("FROM later\nFROM scratch AS later\n"),
            [(1, "later".to_owned(), FloatingReason::NoTag)]
        );
    }

    #[test]
    fn the_platform_flag_and_the_alias_do_not_hide_the_image() {
        assert_eq!(
            found("FROM --platform=linux/amd64 node:22 as web\n"),
            [(1, "node:22".to_owned(), tag("22"))]
        );
        assert_eq!(
            found("FROM --platform=$BUILDPLATFORM golang:1.23 AS build\n"),
            [(1, "golang:1.23".to_owned(), tag("1.23"))]
        );
    }

    #[test]
    fn keywords_are_case_insensitive() {
        assert_eq!(
            found("from alpine:3\n"),
            [(1, "alpine:3".to_owned(), tag("3"))]
        );
    }

    #[test]
    fn an_argument_with_a_default_is_judged_by_its_value() {
        let pinned = format!("ARG BASE=rust@{DIGEST}\nFROM $BASE\nFROM ${{BASE}} AS two\n");
        assert!(found(&pinned).is_empty());
        assert_eq!(
            found("ARG VERSION=1.80\nFROM rust:${VERSION}\n"),
            [(2, "rust:${VERSION}".to_owned(), tag("1.80"))]
        );
        assert_eq!(
            found("ARG VERSION\nFROM rust:${VERSION:-1.79}\n"),
            [(2, "rust:${VERSION:-1.79}".to_owned(), tag("1.79"))]
        );
    }

    #[test]
    fn an_argument_without_a_default_is_reported_by_name() {
        assert_eq!(
            found("ARG BASE\nFROM ${BASE}\n"),
            [(
                2,
                "${BASE}".to_owned(),
                FloatingReason::UnresolvedArgument {
                    name: "BASE".to_owned()
                }
            )]
        );
    }

    #[test]
    fn an_argument_declared_after_the_first_from_does_not_reach_a_later_from() {
        assert_eq!(
            found("FROM scratch\nARG BASE=alpine:3\nFROM $BASE\n"),
            [(
                3,
                "$BASE".to_owned(),
                FloatingReason::UnresolvedArgument {
                    name: "BASE".to_owned()
                }
            )]
        );
    }

    #[test]
    fn a_from_that_continues_over_lines_is_reported_at_its_first_line() {
        assert_eq!(
            found("RUN true\nFROM \\\n  # note\n  python:3.12 \\\n  AS build\n"),
            [(2, "python:3.12".to_owned(), tag("3.12"))]
        );
    }

    #[test]
    fn a_backtick_escape_directive_is_honoured() {
        assert_eq!(
            found("# escape=`\nFROM `\n  python:3.12\n"),
            [(2, "python:3.12".to_owned(), tag("3.12"))]
        );
    }

    #[test]
    fn the_path_is_the_one_the_caller_names() {
        let tags = floating_tags("hub/backend/Dockerfile", "FROM ubuntu\n");
        assert_eq!(tags[0].path, "hub/backend/Dockerfile");
    }

    #[test]
    fn a_floating_tag_becomes_a_problem_view_with_its_line() {
        let tags = floating_tags("Dockerfile", "FROM ubuntu:22.04\n");
        let view = ProblemView::from(&tags[0]);
        assert_eq!(view.line, Some(1));
        assert!(view.message.contains("ubuntu:22.04"), "{}", view.message);
    }
}
