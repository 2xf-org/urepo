# Contract C2: the file

`urepo.toml` at the root of the repository has the keys below, and no other key. urepo reads only the file at the root. A `urepo.toml` in a folder below the root is an error.

`main.rs` checks that the file of `examples/acme` and `every-key.toml` load. Each case in `cases/` is one input, `<name>.toml`, and the error that it gives, `<name>.txt`. Each error names the file, the line, and the fix. The cases that need the projects of a repository run in `crates/cli/tests/contract/file.rs`, with `urepo list`.

## Every key

| Key | Type | Where the design says it |
| --- | --- | --- |
| `name` | string, required | The file |
| `urepo` | string, required: an exact version of urepo | The file |
| `environments` | list of strings, each one time | The file |
| `ignore` | list of strings: folders | The file |
| `passthrough` | list of strings: names of variables | Variables |
| `[env]` | table of strings | Variables |
| `[environment.<name>]` | table. `<name>` must be in `environments` | The file |
| `[environment.<name>].approve` | list of strings: logins | Deploy |
| `[environment.<name>].auto` | boolean | Deploy |
| `[tools]` | table of strings: a tool name to its exact version. A name is a known tool, a `[tool.<name>]`, or an extension, such as `urepo-lang-go` | Tools, Write an extension |
| `[tool.<name>]` | table: a tool that urepo does not know | Tools |
| `[tool.<name>].url` | string: the address of its archive. It may name `{version}` and `{target}`, the platform of the archive. Without `{target}`, one archive is for every platform | The file, Tools |
| `[tool.<name>].targets` | table of strings: the name that the tool gives each platform in its address, by the name that urepo gives it, such as `macos-aarch64 = "aarch64-apple-darwin"`. The lock then holds each of these platforms | Tools |
| `[tool.<name>].programs` | list of strings: the names of its programs. The lock holds its checksum | The file, Tools |
| `[check]` | table | The file |
| `[check].tasks` | list of strings, each one time | The file |
| `[check].runner` | string | Checks |
| `[cache]` | table | The file |
| `[cache].bucket` | string: an `s3://` address | The file |
| `[cache].endpoint` | string: the address of the S3 service | The file |
| `[lang.<name>]` | table: a language that urepo does not ship, or the tasks of one that it ships | Write an extension, Change the tasks of a language |
| `[lang.<name>].detect` | string: a file name | Write an extension |
| `[lang.<name>.task]` | table of tasks | Change the tasks of a language |
| `[deploy.<name>]` | table: a deploy extension in the file | Write an extension |
| `[deploy.<name>].build` | string or list of strings | Write an extension |
| `[deploy.<name>].run` | string or list of strings | Write an extension |
| `[deploy.<name>].verify` | string or list of strings | Say how a project is deployed |
| `[deploy.<name>].keep` | list of strings | Say how a project is deployed |
| `[project.<name>]` | table. `<name>` must be a project | The file |
| `[project.<name>].deploy` | string: `railway`, `wrangler`, `pulumi`, a `[deploy.<name>]`, or an extension in `[tools]`; or a table | The file |
| `[project.<name>.deploy].use` | string, as `deploy` | Say how a project is deployed |
| `[project.<name>.deploy].build` | string or list of strings | Say how a project is deployed |
| `[project.<name>.deploy].run` | string or list of strings | Say how a project is deployed |
| `[project.<name>.deploy].verify` | string or list of strings | Say how a project is deployed |
| `[project.<name>.deploy].keep` | list of strings | Say how a project is deployed |
| `[project.<name>.deploy].<key>` | string: a key of the deploy extension that `use` names, such as `service`, `image`, and `dockerfile` of `railway`. urepo checks it against that extension | Say how a project is deployed, Deploys |
| `[project.<name>].needs` | list of strings: projects | The file |
| `[project.<name>].without` | list of strings: projects that urepo found as links | The file |
| `[project.<name>].folder` | string: the folder of a project, from the root. The project takes the name `<name>`. A folder with no project, a folder of two tables, and a name that another project has are errors | The file |
| `[project.<name>].lang` | string: `rust`, `python`, `js`, or a `[lang.<name>]` | The file |
| `[project.<name>.task]` | table of tasks | Tasks |
| `[project.<name>.task].<task> = false` | boolean `false`: the project does not have the task `<task>` that its language or `[lang.<name>.task]` gives. A task that the project does not have is an error | Tasks |
| `[project.<name>.services]` | table | Local services |
| `[project.<name>.services].compose` | string: a file of the project | Local services |
| `[project.<name>.services].ports` | list of strings | Local services |
| `[project.<name>.services].with` | list of strings: projects | Local services |
| `[project.<name>.tools]` | table of strings, as `[tools]` | Tools |

A task is a string, a list of strings, or a table with these keys:

| Key | Type |
| --- | --- |
| `run` | string or list of strings, required in a table that adds a task |
| `after` | list of strings: `build`, `^build`, or `d:build` |
| `inputs` | list of strings: paths from the folder of the project, and paths with a leading `!`. No `*`, `?`, or `[`, and no path that starts with `/` |
| `outputs` | list of strings |
| `env` | list of strings: names of variables |
| `secrets` | list of strings: names of variables, none of them in `env` |
| `services` | boolean |
| `shards` | whole number, 1 or more |
| `retries` | whole number, 0 or more |
| `runner` | string |

## The cases

| Kind | Cases |
| --- | --- |
| An unknown key, one in each table | `unknown-top-level-key`, `unknown-key-in-check`, `unknown-key-in-cache`, `unknown-key-in-environment`, `unknown-key-in-project`, `unknown-key-in-project-services`, `unknown-key-in-task`, `unknown-key-in-lang`, `unknown-key-in-deploy`, `unknown-key-in-tool`, `unknown-tool` |
| A value of the wrong type, one for each kind | `wrong-type-string`, `wrong-type-list-of-strings`, `wrong-type-boolean`, `wrong-type-table`, `wrong-type-command`, `wrong-type-task`, `wrong-type-whole-number`, `wrong-type-deploy`, `wrong-type-tool-version`, `wrong-type-variable` |
| A key of the old design, with a fix that names the new way | `old-workspace`, `old-release`, `old-store`, `old-depends`, `old-apply`, `old-cache-false`, `old-local`, `old-pass`, `old-ambient` |
| A rule of the file | `missing-name`, `environment-not-listed`, `environment-twice`, `check-task-twice`, `after-cycle`, `deploy-extension-unknown`, `lang-unknown`, `task-true`, `folder-outside`, `inputs-pattern`, `env-and-secret` |
| A rule that needs the projects or the extensions | `unknown-key-in-project-deploy`, `needs-unknown-project`, `without-not-a-link`, `needs-cycle`, `project-matches-no-project`, `urepo-toml-below-root`, `folder-holds-no-project`, `task-removed-not-there` |

An unknown key far from every known key has the fix `remove it`. A key one or two letters from a known key has the fix `write <the known key>`, or, when the table has that key, `add what <key> holds to <the known key>, and remove <key>`. A value of the wrong type has the fix `write <key> = <a value of that type>`. Two folders with one name are not an error: each project takes the shortest end of its path that is unique, such as `crates/config` and `packages/config`.
