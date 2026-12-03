//! Every key of Appendix A, and of the files urepo designs beyond it, is
//! refused with a value of the wrong type, and an unknown key beside it is
//! refused with that key as the nearest known one (W2).
//!
//! The table below is typed from Table 11, not taken from the parser, so a
//! key the parser forgets or misspells fails here by name. Every key of a
//! project file is checked twice: in a project file, and in a root file that
//! makes the workspace root a project (§4.1).

use toml_edit::{DocumentMut, Item, Table, Value};
use urepo_core::config::{
    ExtensionFile, LockFile, Problem, ProblemKind, ProjectFile, ReleaseFile, RootFile,
};

/// A kind of file, with a valid file to change.
#[derive(Clone, Copy, Debug)]
enum File {
    Root,
    /// A root file that also holds the tables of a project file.
    RootProject,
    Project,
    Extension,
    Release,
    Lock,
}

/// A type of Table 11, with a value of another type and the words a
/// problem uses for it.
#[derive(Clone, Copy, Debug)]
enum Type {
    String,
    List,
    Boolean,
    Integer,
    Table,
    StringOrList,
    ListOrPath,
    ListOfLists,
}

impl Type {
    /// A value that is not of this type.
    const fn wrong(self) -> &'static str {
        match self {
            Self::String | Self::Table | Self::StringOrList | Self::ListOrPath => "1",
            Self::List | Self::Boolean | Self::Integer => "\"1\"",
            Self::ListOfLists => "[\"a\"]",
        }
    }

    /// The words of a problem for this type.
    const fn wants(self) -> &'static str {
        match self {
            Self::String => "a string",
            Self::List => "a list of strings",
            Self::Boolean => "a boolean",
            Self::Integer => "an integer",
            Self::Table => "a table",
            Self::StringOrList => "a string or a list of strings",
            Self::ListOrPath => "a list of strings or a path",
            Self::ListOfLists => "a list of lists of strings",
        }
    }
}

/// Whether a table's keys are names a person chooses, such as `[tools]`,
/// where no key is unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keys {
    Fixed,
    Free,
}

/// One key: its file, its table as a dotted path, its name, and its type.
struct Key {
    file: File,
    table: &'static str,
    key: &'static str,
    kind: Type,
    keys: Keys,
}

const fn key(file: File, table: &'static str, key: &'static str, kind: Type) -> Key {
    Key {
        file,
        table,
        key,
        kind,
        keys: Keys::Fixed,
    }
}

const fn free(file: File, table: &'static str, key: &'static str) -> Key {
    Key {
        file,
        table,
        key,
        kind: Type::String,
        keys: Keys::Free,
    }
}

/// Table 11, then the extension file, the release file and the lock file.
const KEYS: &[Key] = &[
    key(File::Root, "workspace", "name", Type::String),
    key(File::Root, "workspace", "urepo", Type::String),
    key(File::Root, "workspace", "extensions", Type::List),
    key(File::Root, "workspace", "roots", Type::List),
    free(File::Root, "tools", "node"),
    free(File::Root, "env", "REGION"),
    free(File::Project, "tools", "python"),
    free(File::Project, "env", "HUB_ENVIRONMENT"),
    key(File::Root, "store", "remote", Type::String),
    key(File::Root, "store", "images", Type::String),
    key(File::Root, "store", "keep", Type::String),
    key(File::Root, "environment.dev", "source", Type::String),
    key(File::Root, "environment.prod", "after", Type::String),
    key(File::Root, "environment.dev", "auto", Type::Boolean),
    key(File::Root, "environment.prod", "soak", Type::String),
    key(File::Root, "environment.prod", "approvals", Type::Integer),
    key(File::Root, "environment.prod", "approvers", Type::List),
    key(File::Root, "environment.prod", "window", Type::Table),
    key(File::Root, "environment.prod.window", "days", Type::List),
    key(File::Root, "environment.prod.window", "from", Type::String),
    key(File::Root, "environment.prod.window", "to", Type::String),
    key(File::Root, "environment.prod.window", "zone", Type::String),
    key(File::Root, "contract.api", "paths", Type::List),
    key(File::Root, "contract.api", "binds", Type::List),
    key(File::Root, "contract.api", "check", Type::String),
    key(File::Project, "project", "name", Type::String),
    key(File::Project, "project", "depends", Type::List),
    key(File::Project, "project", "requires", Type::List),
    key(File::Project, "task.test", "run", Type::StringOrList),
    key(File::Project, "task.test", "description", Type::String),
    key(File::Project, "task.test", "after", Type::List),
    key(File::Project, "task.test", "inputs", Type::List),
    key(File::Project, "task.test", "outputs", Type::List),
    key(File::Project, "task.test", "pass", Type::List),
    key(File::Project, "task.test", "secrets", Type::List),
    key(File::Project, "task.test", "ambient", Type::List),
    key(File::Project, "task.test", "images", Type::List),
    key(File::Project, "task.test", "cache", Type::Boolean),
    key(File::Project, "task.test", "local", Type::Boolean),
    key(File::Project, "task.test", "confirm", Type::String),
    key(File::Project, "task.test", "platform", Type::String),
    key(File::Project, "task.test", "runner", Type::String),
    key(File::Project, "task.test", "cpus", Type::Integer),
    key(File::Project, "task.test", "exclusive", Type::Boolean),
    key(File::Project, "image.api", "dockerfile", Type::String),
    key(File::Project, "image.api", "target", Type::String),
    key(File::Project, "image.api", "context", Type::List),
    key(File::Project, "stack", "compose", Type::StringOrList),
    key(File::Project, "stack", "build", Type::Boolean),
    key(File::Project, "stack", "profiles", Type::List),
    key(File::Project, "stack", "ports", Type::List),
    key(File::Project, "release.prod", "use", Type::String),
    key(File::Project, "release.prod", "apply", Type::String),
    key(File::Project, "release.prod", "current", Type::String),
    key(File::Project, "release.prod", "plan", Type::String),
    key(File::Project, "release.prod", "before", Type::List),
    key(File::Project, "release.prod", "finally", Type::List),
    key(File::Project, "release.prod", "instances", Type::ListOrPath),
    key(File::Project, "release.prod", "rollout", Type::ListOfLists),
    key(File::Project, "release.prod", "runner", Type::String),
    key(File::Project, "release.prod", "after", Type::String),
    key(File::Project, "release.prod", "soak", Type::String),
    key(File::Project, "release.prod", "window", Type::Table),
    key(File::Project, "release.prod", "approvals", Type::Integer),
    key(File::Project, "release.prod", "approvers", Type::List),
    key(File::Extension, "extension", "name", Type::String),
    key(File::Extension, "extension", "schema", Type::Integer),
    key(File::Extension, "detect", "file", Type::String),
    key(File::Extension, "task.build", "run", Type::StringOrList),
    key(File::Extension, "commands", "discover", Type::String),
    key(File::Extension, "commands", "tasks", Type::String),
    key(File::Extension, "commands", "inputs", Type::String),
    key(File::Extension, "commands", "instances", Type::String),
    key(File::Extension, "commands", "current", Type::String),
    key(File::Extension, "commands", "plan", Type::String),
    key(File::Extension, "commands", "apply", Type::String),
    key(File::Release, "", "commit", Type::String),
    key(File::Release, "", "requested_by", Type::String),
    key(File::Release, "", "override", Type::List),
    key(File::Release, "", "reason", Type::String),
    key(File::Lock, "", "v", Type::Integer),
    key(File::Lock, "urepo", "version", Type::String),
    key(File::Lock, "urepo", "checksums", Type::Table),
    key(
        File::Lock,
        "tools.node.\"24.18.0\".linux-x86_64",
        "url",
        Type::String,
    ),
    key(
        File::Lock,
        "tools.node.\"24.18.0\".linux-x86_64",
        "hash",
        Type::String,
    ),
];

/// Each key with each kind of file that holds it.
fn cases() -> Vec<(File, &'static Key)> {
    let mut cases = Vec::new();
    for key in KEYS {
        cases.push((key.file, key));
        if let File::Project = key.file {
            cases.push((File::RootProject, key));
        }
    }
    cases
}

/// A valid root file, with every R table the key table changes.
const ROOT_BASE: &str = r#"
[workspace]
name = "cloud"
urepo = "0.1.0"

[tools]
node = "24.18.0"

[env]
REGION = "eu"

[store]

[environment.dev]
source = "main"

[environment.prod]
after = "dev"

[environment.prod.window]
days = ["sat"]
from = "01:00"
to = "06:00"
zone = "UTC"

[contract.api]
paths = ["api/**"]
binds = ["hub", "portal"]
"#;

/// The tables of a valid project file besides `[tools]` and `[env]`, each
/// of which the key table changes.
const PROJECT_TABLES_BASE: &str = r#"
[project]

[task.test]
run = "make test"

[image.api]

[stack]

[release.prod]
apply = "deploy"
"#;

/// A valid file of each kind, with every table the key table changes.
fn base(file: File) -> String {
    match file {
        File::Root => ROOT_BASE.to_owned(),
        File::RootProject => format!("{ROOT_BASE}{PROJECT_TABLES_BASE}"),
        File::Project => format!(
            "[tools]\npython = \"3.13.2\"\n\n[env]\nHUB_ENVIRONMENT = \"test\"\n{PROJECT_TABLES_BASE}"
        ),
        File::Extension => r#"
[extension]
name = "cmake"
schema = 1

[detect]
file = "CMakeLists.txt"

[task.build]
run = "cmake --build build"

[commands]
"#
        .to_owned(),
        File::Release => "commit = \"7c1e0d4a9b1f\"\n".to_owned(),
        File::Lock => r#"
v = 1

[urepo]
version = "0.1.0"

[urepo.checksums]

[tools.node."24.18.0".linux-x86_64]
url = "https://nodejs.org/node.tar.xz"
hash = "b3:0000000000000000000000000000000000000000000000000000000000000000"
"#
        .to_owned(),
    }
}

/// The problems of `source` read as a file of kind `file`.
fn problems(file: File, source: &str) -> Vec<Problem> {
    let result = match file {
        File::Root | File::RootProject => RootFile::parse(source).map(drop),
        File::Project => ProjectFile::parse(source).map(drop),
        File::Extension => ExtensionFile::parse(source).map(drop),
        File::Release => {
            let environment = "prod".parse().expect("a valid name");
            let project = "hub".parse().expect("a valid name");
            ReleaseFile::parse(source, environment, project).map(drop)
        }
        File::Lock => LockFile::parse(source).map(drop),
    };
    result.err().unwrap_or_default()
}

/// The base file of kind `file` with `change` applied to the table of `key`.
fn changed(file: File, key: &Key, change: impl FnOnce(&mut Table)) -> String {
    let mut document: DocumentMut = base(file).parse().expect("the base files are TOML");
    let mut table = document.as_table_mut();
    if !key.table.is_empty() {
        let path = toml_edit::Key::parse(key.table).expect("the key table's paths are TOML keys");
        for segment in path {
            table = table[segment.get()]
                .as_table_mut()
                .expect("the base file has every table of the key table");
        }
    }
    change(table);
    document.to_string()
}

/// The dotted path of `name` in the table of `key`.
fn dotted(key: &Key, name: &str) -> String {
    let table = key.table.replace('"', "");
    if table.is_empty() {
        name.to_owned()
    } else {
        format!("{table}.{name}")
    }
}

#[test]
fn every_base_file_is_valid() {
    for file in [
        File::Root,
        File::RootProject,
        File::Project,
        File::Extension,
        File::Release,
        File::Lock,
    ] {
        assert_eq!(
            problems(file, &base(file)),
            [],
            "the base {file:?} file has problems"
        );
    }
}

#[test]
fn every_key_refuses_a_value_of_the_wrong_type() {
    let mut failures = Vec::new();
    for (file, key) in cases() {
        let source = changed(file, key, |table| {
            let wrong: Value = key.kind.wrong().parse().unwrap();
            table[key.key] = Item::Value(wrong);
        });
        let found = problems(file, &source);
        let expected = ProblemKind::WrongType {
            key: dotted(key, key.key),
            wants: key.kind.wants(),
        };
        let reported = found.iter().find(|problem| problem.kind == expected);
        match reported {
            Some(problem) if problem.line.is_some() => {}
            _ => failures.push(format!(
                "{file:?} {}: wanted {expected:?}, found {found:?}",
                dotted(key, key.key)
            )),
        }
    }
    assert!(
        failures.is_empty(),
        "{} keys:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn every_unknown_key_names_its_nearest_neighbour() {
    let mut failures = Vec::new();
    for (file, key) in cases() {
        if key.keys == Keys::Free {
            continue;
        }
        let unknown = format!("{}x", key.key);
        let source = changed(file, key, |table| {
            table[&unknown] = toml_edit::value("x");
        });
        let found = problems(file, &source);
        let expected = ProblemKind::UnknownKey {
            key: dotted(key, &unknown),
            nearest: Some(key.key.to_owned()),
        };
        let reported = found.iter().find(|problem| problem.kind == expected);
        match reported {
            Some(problem) if problem.line.is_some() => {}
            _ => failures.push(format!(
                "{file:?} {}: wanted {expected:?}, found {found:?}",
                dotted(key, key.key)
            )),
        }
    }
    assert!(
        failures.is_empty(),
        "{} keys:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
