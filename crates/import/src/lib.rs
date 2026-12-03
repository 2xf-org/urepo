//! The `urepo-import` command: `urepo-import mise` translates a `mise.toml`
//! into tools, variables and tasks, once and for good.
//!
//! urepo replaces mise, so the import is a migration in one direction. It
//! reads the workspace's `mise.toml`, and the `mise.toml` of each project
//! folder it is given, and edits `urepo.toml` files in place, so comments
//! and existing keys stay. It never writes or deletes a `mise.toml`: its view
//! says how many entries are translated and how many remain to port by hand,
//! and when the `mise.toml` can be deleted. A task is translated only when it
//! means exactly the same in urepo; any other task is listed with the reason
//! and what urepo offers instead. A key that already exists is left alone,
//! so running the import twice changes nothing the second time.
//!
//! Every task has a home. A task that names no project below the root belongs
//! to the root project, as `[task.N]` at the end of the root file. urepo
//! reads a colon in an address as a project and then a task, so a colon in the
//! name of a root task becomes `-` (`policy:docs` is `policy-docs`), and the
//! view lists each rename. Two names that map to one address leave the second
//! to port by hand.
//!
//! | In mise | In urepo |
//! | --- | --- |
//! | `[tools]` entry of the catalog with an exact version | `[tools]` of the file of the `mise.toml`'s folder |
//! | `[tools]` `rust` | to port: pin the toolchain in `rust-toolchain.toml` |
//! | `[tools]` unknown to the catalog, or a version that is not exact | to port, with the tool's name in the summary |
//! | `[env]` string value, `{{vars.x}}` replaced | `[env]` of the same file |
//! | `[env]` table value, `_` directives, other templates | to port |
//! | `[env]` relative path in the workspace's `mise.toml` | to port: tasks of a project run in its folder |
//! | task named `a:b:c` where `a/b` is a project | task `c` of project `a/b` |
//! | task of a project's own `mise.toml` | task of that project |
//! | task with `dir` naming a project | task of that project, named by the last part of its name |
//! | task that names no project | task of the root project, colons in its name become `-` |
//! | `dir` that is no project, or a name and a `dir` of two projects | to port |
//! | `run` string or list | `run`: one string, or a list |
//! | `run` multi-line without a shebang | `run`: one string, run by `sh -c` |
//! | `run` that is one `#!/bin/sh` or `#!/usr/bin/env sh` script | `run`: the script |
//! | `run` that is one script of another interpreter | the script written to `tools/tasks/<name>`, executable, and `run` is its path |
//! | leading `mise run x` entries, `{ tasks = [...] }` entries, and `depends` | `after` |
//! | `mise run x` after a command | `urepo task run <address>` at that position |
//! | task of only `depends` or only `mise run` entries | `run = "true"`, `after`, and `cache = false` |
//! | other commands that call `mise`, or read `MISE_` variables | to port |
//! | `depends_post`, `wait_for`, `run_windows`, task `env`, task `tools`, `shell`, `file` | to port, with what urepo offers instead |
//! | `description`, `confirm`, `sources`, `outputs` | `description`, `confirm`, `inputs`, `outputs` |
//! | `{{vars.x}}` in a text | the value of `x` in `[vars]` |
//! | any other template | to port |
//! | a command that names a path of the root, in a task placed in a project by its name | to port: it now runs in the project's folder |
//! | a task that needs a task to port by hand, or two tasks of one address | to port |
//! | `alias`, `hide`, `quiet`, `silent` | task translated; the key is listed in `notes` |
//! | script files in `mise-tasks` and its kin | to port |
//! | `[settings]` and other tables | listed in `ignored` |
//!
//! A task that only runs other tasks becomes `run = "true"` with `after` and
//! `cache = false`: it runs the tasks it needs and then a command that does
//! nothing, and since it records no result it always asks its tasks again.

mod command;
mod edited_files;
mod import_error;
mod import_request;
mod import_view;
mod mise;
mod mise_place;
mod mise_task;
mod mise_template;
mod text;
mod urepo_tables;

// The command.
pub use command::main;

// Entry functions.
pub use mise::{mise, mise_workspace};

// Views.
pub use import_view::ImportView;

// The types the views and the requests carry.
pub use import_request::ImportRequest;
pub use import_view::{ChangeAction, Outcome};

// Exported for the suite, which tests these below the commands.
pub use import_error::ImportError;
