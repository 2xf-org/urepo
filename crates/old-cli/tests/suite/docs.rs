//! The docs against the code that reads them. Every complete configuration sample in `docs/` loads
//! with the core's own functions, every record sample of the messages page parses as a record, and
//! every command in `urepo --help` appears in the command reference.
//!
//! A fenced `toml` block is a complete file when its first line is a marker, a comment that holds
//! the path of the file:
//!
//! | First line                        | Parsed as                                   |
//! | --------------------------------- | ------------------------------------------- |
//! | `# .urepo/urepo.toml`             | A root file                                 |
//! | `# <folder>/urepo.toml`           | A project file                              |
//! | `# .urepo/urepo.lock`             | A lock file                                 |
//! | `# .urepo/extensions/<name>.toml` | An extension file, whose name is the file's |
//! | `# .urepo/tools/<tool>.toml`      | A tool file, whose name is the file's       |
//!
//! A block without a marker is a fragment, and nothing parses it. A `json` block of
//! `docs/reference/messages.md` follows the comment line `<!-- message: record -->`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use urepo_old_core::config::{ExtensionFile, LockFile, Problem, ProjectFile, RootFile, ToolFile};
use urepo_old_core::store::Record;

/// The page whose `json` blocks are messages.
const MESSAGES: &str = "reference/messages.md";

/// The command reference page checked against `urepo --help`.
const CLI_REFERENCE: &str = "reference/cli.md";

/// A fenced block: the line of its opening fence, the line before that fence, and its lines.
struct Block<'text> {
    fence: usize,
    before: &'text str,
    lines: Vec<&'text str>,
}

/// The kind of file a marker names.
#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Root,
    Project,
    Lock,
    Extension { name: String },
    Tool { name: String },
}

fn docs_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs")
}

/// Every Markdown page below `docs/`, sorted, as its path below `docs/` and its text.
fn pages() -> Vec<(String, String)> {
    let docs = docs_folder();
    let mut found = Vec::new();
    let mut folders = vec![docs.clone()];
    while let Some(folder) = folders.pop() {
        for item in fs::read_dir(&folder).expect("a folder of docs can be listed") {
            let path = item.expect("a folder entry can be read").path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "md") {
                let name = path
                    .strip_prefix(&docs)
                    .expect("a page is below docs")
                    .to_string_lossy()
                    .replace('\\', "/");
                let text = fs::read_to_string(&path).expect("a page can be read");
                found.push((name, text));
            }
        }
    }
    found.sort();
    found
}

/// The fenced blocks of `language` in `text`.
fn blocks<'text>(text: &'text str, language: &str) -> Vec<Block<'text>> {
    let mut found = Vec::new();
    let mut current: Option<Block<'text>> = None;
    let mut open = false;
    let mut previous = "";
    for (index, line) in text.lines().enumerate() {
        if let Some(info) = line.trim_start().strip_prefix("```") {
            if open {
                found.extend(current.take());
            } else if info == language {
                current = Some(Block {
                    fence: index + 1,
                    before: previous.trim(),
                    lines: Vec::new(),
                });
            }
            open = !open;
        } else if let Some(block) = &mut current {
            block.lines.push(line);
        }
        previous = line;
    }
    found
}

/// The path a marker line holds, or `None` when the line is no marker: a comment that names a
/// file of urepo.
fn marker_path(line: &str) -> Option<&str> {
    let path = line.strip_prefix("# ")?.trim();
    let named = path.ends_with(".toml") || path.ends_with(".lock");
    (named && !path.contains(' ')).then_some(path)
}

/// The kind of file the marker `path` names, or why it names none.
fn kind(path: &str) -> Result<Kind, String> {
    if path == ".urepo/urepo.toml" {
        return Ok(Kind::Root);
    }
    if path == ".urepo/urepo.lock" {
        return Ok(Kind::Lock);
    }
    if path.ends_with("/urepo.toml") {
        return Ok(Kind::Project);
    }
    if let Some(name) = path
        .strip_prefix(".urepo/extensions/")
        .and_then(|rest| rest.strip_suffix(".toml"))
    {
        return Ok(Kind::Extension {
            name: name.to_owned(),
        });
    }
    if let Some(name) = path
        .strip_prefix(".urepo/tools/")
        .and_then(|rest| rest.strip_suffix(".toml"))
    {
        return Ok(Kind::Tool {
            name: name.to_owned(),
        });
    }
    Err(format!("`{path}` is not the path of a file of urepo"))
}

/// One line for each problem of `file`, as `page:line: problem`.
fn located(page: &str, block: &Block<'_>, problems: &[Problem]) -> Vec<String> {
    problems
        .iter()
        .map(|problem| {
            let line = block.fence + problem.line.unwrap_or(0);
            format!("{page}:{line}: {problem}")
        })
        .collect()
}

/// The problems of one `toml` block, as `page:line: problem`. A fragment has none.
fn toml_problems(page: &str, block: &Block<'_>) -> Vec<String> {
    let Some(path) = block.lines.first().and_then(|line| marker_path(line)) else {
        return Vec::new();
    };
    let at = |reason: String| vec![format!("{page}:{}: {reason}", block.fence + 1)];
    let kind = match kind(path) {
        Ok(kind) => kind,
        Err(reason) => return at(reason),
    };
    let text = block.lines.join("\n");
    match kind {
        Kind::Root => RootFile::parse(&text).map_or_else(|p| located(page, block, &p), |_| vec![]),
        Kind::Project => {
            ProjectFile::parse(&text).map_or_else(|p| located(page, block, &p), |_| vec![])
        }
        Kind::Lock => LockFile::parse(&text).map_or_else(|p| located(page, block, &p), |_| vec![]),
        Kind::Extension { name } => match ExtensionFile::parse(&text) {
            Err(problems) => located(page, block, &problems),
            Ok(file) if file.name.as_str() == name => Vec::new(),
            Ok(file) => at(format!(
                "the extension is named `{}` and its file `{name}`",
                file.name
            )),
        },
        Kind::Tool { name } => match name.parse() {
            Ok(tool) => {
                ToolFile::parse(&text, tool).map_or_else(|p| located(page, block, &p), |_| vec![])
            }
            Err(error) => at(format!("`{name}` is not a tool: {error}")),
        },
    }
}

/// Every problem of every `toml` block of `pages`.
fn all_toml_problems(pages: &[(String, String)]) -> Vec<String> {
    pages
        .iter()
        .flat_map(|(page, text)| {
            blocks(text, "toml")
                .into_iter()
                .flat_map(|block| toml_problems(page, &block))
        })
        .collect()
}

/// Why `json` is not the message `kind` names, or `None` when it is.
fn message_problem(kind: &str, json: &str) -> Option<String> {
    if kind != "record" {
        return Some(format!("`{kind}` names no message"));
    }
    Record::parse(json.as_bytes())
        .is_none()
        .then(|| "it is not a record".to_owned())
}

/// The message a block shows, from the comment line before its fence.
fn message_kind<'text>(block: &Block<'text>) -> Option<&'text str> {
    block
        .before
        .strip_prefix("<!-- message: ")?
        .strip_suffix(" -->")
}

/// The problems of the `json` blocks of the messages page `text`, and the messages it shows.
fn message_problems(page: &str, text: &str) -> (Vec<String>, Vec<String>) {
    let (mut problems, mut shown) = (Vec::new(), Vec::new());
    for block in blocks(text, "json") {
        let line = block.fence;
        let Some(kind) = message_kind(&block) else {
            problems.push(format!(
                "{page}:{line}: a `json` block follows no `<!-- message: ... -->` line"
            ));
            continue;
        };
        shown.push(kind.to_owned());
        if let Some(reason) = message_problem(kind, &block.lines.join("\n")) {
            problems.push(format!("{page}:{line}: {reason}"));
        }
    }
    (problems, shown)
}

/// Parses the subcommand names listed under `Commands:` in clap `--help` output.
fn help_subcommands(help: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_commands = false;
    for line in help.lines() {
        if line == "Commands:" {
            in_commands = true;
            continue;
        }
        if !in_commands {
            continue;
        }
        if line.is_empty() {
            break;
        }
        if !line.starts_with("  ") {
            break;
        }
        if let Some(name) = line.split_whitespace().next()
            && name != "help"
        {
            names.push(name.to_owned());
        }
    }
    names
}

/// Walks `urepo --help` recursively and returns every leaf command path (such as `urepo task run`
/// or `urepo store clean`).
fn cli_leaf_commands(prefix: &[&str]) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_urepo-old"))
        .args(prefix)
        .arg("--help")
        .output()
        .expect("urepo --help runs");
    assert!(
        output.status.success(),
        "urepo {} --help failed: {}",
        prefix.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("urepo --help is UTF-8");
    let children = help_subcommands(&stdout);
    if children.is_empty() {
        return vec![format!("urepo {}", prefix.join(" "))];
    }
    let mut found = Vec::new();
    for child in children {
        let mut next: Vec<&str> = prefix.to_vec();
        next.push(&child);
        found.extend(cli_leaf_commands(&next));
    }
    found
}

fn block_of<'text>(text: &'text str) -> Block<'text> {
    blocks(text, "toml")
        .pop()
        .expect("the text holds a toml block")
}

#[test]
#[ignore = "old docs replaced"]
fn every_complete_configuration_sample_loads() {
    let problems = all_toml_problems(&pages());
    assert!(
        problems.is_empty(),
        "samples that do not load:\n{}",
        problems.join("\n")
    );
}

#[test]
#[ignore = "old docs replaced"]
fn the_docs_hold_a_sample_of_each_kind_of_file() {
    let mut kinds = Vec::new();
    for (_, text) in pages() {
        for block in blocks(&text, "toml") {
            let kind = block
                .lines
                .first()
                .and_then(|line| marker_path(line))
                .map(|path| kind(path).expect("every marker in the docs names a kind"));
            kinds.extend(kind.map(|kind| match kind {
                Kind::Root => "root",
                Kind::Project => "project",
                Kind::Lock => "lock",
                Kind::Extension { .. } => "extension",
                Kind::Tool { .. } => "tool",
            }));
        }
    }
    for wanted in ["root", "project", "lock", "extension", "tool"] {
        assert!(kinds.contains(&wanted), "no sample of a {wanted} file");
    }
}

#[test]
#[ignore = "old docs replaced"]
fn every_message_sample_parses_as_the_message_it_shows() {
    let (page, text) = pages()
        .into_iter()
        .find(|(page, _)| page == MESSAGES)
        .expect("the messages page exists");
    let (problems, _) = message_problems(&page, &text);
    assert!(
        problems.is_empty(),
        "messages that do not parse:\n{}",
        problems.join("\n")
    );
}

#[test]
#[ignore = "old docs replaced"]
fn the_messages_page_shows_a_record() {
    let (page, text) = pages()
        .into_iter()
        .find(|(page, _)| page == MESSAGES)
        .expect("the messages page exists");
    let (_, shown) = message_problems(&page, &text);
    assert!(
        shown.iter().any(|kind| kind == "record"),
        "no sample of a record"
    );
}

#[test]
#[ignore = "old docs replaced"]
fn every_cli_command_appears_in_the_command_reference() {
    let (_, text) = pages()
        .into_iter()
        .find(|(page, _)| page == CLI_REFERENCE)
        .expect("the command reference page exists");
    let commands = cli_leaf_commands(&[]);
    assert!(!commands.is_empty(), "urepo --help must report commands");
    let missing: Vec<String> = commands
        .into_iter()
        .filter(|command| !text.contains(&format!("`{command}")))
        .collect();
    assert!(
        missing.is_empty(),
        "commands missing from docs/{CLI_REFERENCE}:\n  {}",
        missing.join("\n  ")
    );
}

#[test]
fn a_toml_block_without_a_marker_is_a_fragment() {
    let text = "```toml\n[task]\nnot_a_key = 1\n```\n";
    assert!(toml_problems("page.md", &block_of(text)).is_empty());
}

#[test]
fn a_sample_with_an_unknown_key_is_reported_with_its_page_and_line() {
    let text = "Intro.\n\n```toml\n# .urepo/urepo.toml\n[workspace]\nname = \"a\"\nurepo = \"0.1.0\"\nnamee = \"b\"\n```\n";
    let problems = toml_problems("concepts/page.md", &block_of(text));
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].starts_with("concepts/page.md:8: "),
        "{problems:?}"
    );
    assert!(problems[0].contains("namee"), "{problems:?}");
}

#[test]
fn a_marker_that_names_no_kind_of_file_is_reported() {
    let text = "```toml\n# .urepo/other.toml\nkey = 1\n```\n";
    let problems = toml_problems("page.md", &block_of(text));
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("page.md:2: "), "{problems:?}");
}

#[test]
fn an_extension_is_named_as_its_file() {
    let text =
        "```toml\n# .urepo/extensions/other.toml\n[extension]\nname = \"cmake\"\nschema = 1\n```\n";
    let problems = toml_problems("page.md", &block_of(text));
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("cmake"), "{problems:?}");
}

#[test]
fn a_message_of_another_type_is_reported() {
    let text = "<!-- message: tasks answer -->\n```json\n{\"v\": 1, \"ok\": true}\n```\n";
    let (problems, _) = message_problems("messages.md", text);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("messages.md:2: "), "{problems:?}");
}

#[test]
fn a_request_that_asks_another_question_is_reported() {
    let text = "<!-- message: plan request -->\n```json\n{\"v\": 1, \"ask\": \"tasks\", \"project\": \"core\"}\n```\n";
    let (problems, _) = message_problems("messages.md", text);
    assert_eq!(problems.len(), 1, "{problems:?}");
}

#[test]
fn a_json_block_without_a_message_line_is_reported() {
    let (problems, _) = message_problems("messages.md", "```json\n{}\n```\n");
    assert_eq!(problems.len(), 1, "{problems:?}");
}

#[test]
fn help_subcommands_parses_clap_command_lists() {
    let help = "Usage: urepo [COMMAND]\n\nCommands:\n  task  Run tasks\n  ui    Serve UI\n  help  Print help\n\nOptions:\n  -h, --help\n";
    assert_eq!(help_subcommands(help), ["task", "ui"]);
}
