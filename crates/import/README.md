# urepo-import

`urepo-import` translates a repository's `mise.toml` files into urepo's configuration, once. It is a command of its own, installed with `cargo install --locked urepo-import`, so the `urepo` binary carries no importer. [Moving from mise](../../docs/guides/mise.md) shows how to use it.

```text
urepo-import mise [--dry-run] [--json] [-C <folder>] [--quiet]
```

It reads the workspace's `mise.toml` and that of each project folder that holds one, edits `.urepo/urepo.toml` and project files in place, and never writes a `mise.toml`. Its view is one `Serialize` struct with `v` first, printed as text or, with `--json`, as one JSON document, and its exit statuses are those of `urepo`: 0 on success, 2 for a missing or invalid `mise.toml` or a result that would not load, and 4 when the world refuses a read or a write.

## Layout

The crate depends on `urepo-sys`, `urepo-core`, and `urepo-ext`, which finds the projects as `urepo` does; nothing depends on it. [`modules.toml`](modules.toml) orders its modules, enforced by `crates/policies/tests/modules.rs`.

| Module | Holds |
| --- | --- |
| `mise.rs` | The import of every `mise.toml` of a workspace (`mise`, `mise_workspace`) |
| `mise_task.rs`, `mise_place.rs`, `mise_template.rs` | One task: what it becomes, where it goes, and its `{{vars.x}}` templates |
| `urepo_tables.rs`, `edited_files.rs` | Writing into urepo files in place, keeping their comments |
| `import_request.rs`, `import_view.rs`, `import_error.rs` | The request, the view, and the errors |
| `command.rs`, `text.rs` | The command's arguments and its text, JSON and exit status |

`lib.rs` holds the table of every translation rule.
