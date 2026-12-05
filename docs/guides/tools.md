# Tools

A tool is a program at an exact version. `[tools]` pins each program that tasks use, so every laptop and every CI runner uses the same Node, Python, and uv.

## Pin a tool

```toml
[tools]
node   = "24.18.0"
python = "3.11.14"
uv     = "0.10.9"
```

urepo knows where to get `python`, `node`, `uv`, `pnpm`, `bun`, `pulumi`, `railway`, and `cargo-nextest`. Rust stays with rustup and `rust-toolchain.toml`.

To give one project a different version, write `[project.<name>.tools]`:

```toml
[project.a.tools]
python = "3.13.2"
```

## Install the tools

`urepo install` installs every pinned tool:

```text
$ urepo install
node     24.18.0   installed
python   3.11.14   ready
uv       0.10.9    ready
```

You do not have to run it. A task, or a program that you type, installs a tool the first time that it needs it. To install all the tools at one time, such as on a new laptop or in a CI image, run `urepo install`.

## The lock

`urepo.lock` holds the address and the checksum of each tool for each platform. When you change a pin, `urepo install` writes the lock:

```text
$ urepo install
node     24.19.0   installed
python   3.11.14   ready
uv       0.10.9    ready

updated urepo.lock
```

Commit `urepo.lock`. CI refuses a lock that is behind:

```text
$ urepo install
urepo.lock is behind urepo.toml: node 24.19.0 is not in it
  fix: run urepo install on your machine, and commit urepo.lock
```

## Use the tools in your shell

The installer puts one folder, `~/.urepo/bin`, on your `PATH`. It holds `urepo`, and one entry for each program of each known tool, such as `node`, `npm`, and `npx`.

- Inside a repository, a name runs the pinned version.
- In the folder of a project that pins its own version, a name runs that version.
- Outside a repository, or for a tool that the repository does not pin, a name runs the next program of that name on `PATH`.

So you type `python script.py`. There is no urepo command for it.

A tool of a `[tool.<name>]` table is on the `PATH` of the tasks of its repository only. When the table replaces where urepo gets a known tool, the entry of that name runs the next program on `PATH` in that repository.

A name that you type never changes the lock. When the lock does not have the pin, the name fails:

```text
$ node --version
urepo.lock is behind urepo.toml: node 24.19.0 is not in it
  fix: urepo install
```

The folder has two limits:

- `sudo`, cron, and other programs that do not read your shell profile do not see the folder.
- On Windows, a tool that is installed for the whole machine comes first on `PATH`.

## Tasks use only the pinned tools

A task gets the folders of its pinned tools on its `PATH`. It does not see the other programs of your machine. A task that calls `python` gets the pinned Python on every machine.

## Add a tool that urepo does not know

A `[tool.<name>]` table adds a program. `url` is the address of its archive, and `programs` names its programs. `url` can hold `{version}` and `{target}`, which urepo replaces with the pinned version and the platform. Pin the tool in `[tools]`, as any other tool. The lock holds its checksum.

```toml
[tools]
hello = "1.0.0"

[tool.hello]
url      = "https://example.com/hello-{version}-{target}.tar.gz"
programs = ["hello"]
```

## Pin urepo

The `urepo` key pins urepo itself:

```toml
urepo = "202612.5.0"
```

When the installed urepo has a different version, it downloads the pinned version and runs it.
