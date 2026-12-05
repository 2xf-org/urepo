# urepo

urepo tests and deploys the projects of a repository. It runs only the tasks that a commit changes, and it deploys each project through `dev`, `qa`, and `prod`.

## Install

On Linux and macOS:

```sh
curl -fsSL https://github.com/2xf-org/urepo/releases/latest/download/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://github.com/2xf-org/urepo/releases/latest/download/install.ps1 | iex
```

## Example

The repository `acme` has four projects. `a` and `b` are Python web apps, `c` is a website, and `d` is a Python package that `a` and `b` use. One file at the root says what you decide:

```toml
# urepo.toml
name         = "acme"
urepo        = "202612.5.0"
environments = ["dev", "qa", "prod"]

[tools]
node   = "24.18.0"
python = "3.11.14"
uv     = "0.10.9"

[check]
tasks = ["build", "test", "lint"]

[project.a]
deploy = "railway"

[project.b]
deploy = "railway"

[project.c]
deploy = "wrangler"
```

urepo finds the projects, and finds that `a` and `b` need `d`, in their manifests. Run the tests:

```sh
urepo run test
```

Edit `c/index.html`, and run the tests again. Only the tests of `c` run:

```text
$ urepo run test
c:test   ran      3s   index.html changed
a:test   cached
b:test   cached
d:test   cached
```

Merge the change. urepo builds `c` and deploys it to `dev`. `urepo deploy` shows what each environment runs:

```text
$ urepo deploy
project   dev       qa                   prod
a         8d2c7f0   8d2c7f0              8d2c7f0
b         8d2c7f0   8d2c7f0              8d2c7f0
c         3e1f0c2   8d2c7f0   1 behind   8d2c7f0   1 behind
```

## Documentation

- [Tutorial](docs/tutorial.md): follow `acme` from a change to a deploy in `prod`.
- [Guides](docs/README.md): projects, tasks, builds, environments, services, tools, and CI.
- [Commands](docs/reference/commands.md) and [the file](docs/reference/file.md).
