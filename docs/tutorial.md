# Tutorial

In this tutorial, you add urepo to the repository `acme`. Then you follow three changes from your editor to `prod`. You see that urepo tests only what a change touches, and deploys each project by itself.

You need:

- urepo. The [README](../README.md#install) shows how to install it.
- A GitHub repository with the folders `a`, `b`, `c`, and `d` of [`examples/acme`](../examples/acme), and its `.gitignore`. Do not copy its `urepo.toml`: `urepo init` writes one.
- A login of `gh`.
- The secrets of Railway and Cloudflare in the GitHub environments `dev`, `qa`, and `prod`. See [Railway](guides/railway.md) and [Cloudflare Workers](guides/wrangler.md).

## The repository

`acme` has four projects:

```text
acme/
├── .gitignore
├── a/
│   ├── pyproject.toml
│   └── app.py
├── b/
│   ├── pyproject.toml
│   └── app.py
├── c/
│   ├── package.json
│   ├── wrangler.jsonc
│   └── index.html
└── d/
    ├── pyproject.toml
    └── prices.py
```

`a` and `b` are Python web apps. `c` is a website. `d` is a Python package. A manifest, such as `pyproject.toml`, says what a project uses. `a` and `b` use `d`, and each one says so in its manifest:

```toml
# a/pyproject.toml
[project]
name         = "a"
dependencies = ["d"]

[tool.uv.sources]
d = { path = "../d" }
```

## 1. Add urepo

Run `urepo init` at the root of the repository:

```text
$ urepo init
found 4 projects
  a   python   needs d   (a/pyproject.toml)
  b   python   needs d   (b/pyproject.toml)
  c   js
  d   python

wrote urepo.toml
wrote .github/workflows/check.yml
```

urepo finds the projects and their links in the manifests. You do not write them down.

Open `urepo.toml`. Keep the lines that `urepo init` wrote: `name`, `urepo`, and the tasks that a pull request must pass. Add the environments, the tools, and how each project is deployed. The file is then:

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

Run `urepo init` again. It writes the deploy workflow, and names the two rules to set on GitHub:

```text
$ urepo init
updated .github/workflows/check.yml
wrote .github/workflows/deploy.yml

Only main deploys when GitHub holds two rules:
  dev, qa, and prod accept only main   Settings, Environments, Deployment branches
  main is protected                    Settings, Branches
```

Set the two rules. [Only main deploys](guides/environments.md#only-main-deploys) tells you why.

Install the tools that `[tools]` pins. urepo writes their checksums in `urepo.lock`:

```text
$ urepo install
node     24.18.0   installed
python   3.11.14   installed
uv       0.10.9    installed

wrote urepo.lock
```

See what urepo found:

```text
$ urepo list
project   lang     needs   deploys with   tasks
a         python   d       railway        test lint
b         python   d       railway        test lint
c         js               wrangler       build test lint dev
d         python                          test lint
```

`d` has no deploy. It is part of the builds of `a` and `b`.

Run the tests one time, so that urepo has a result of each task:

```sh
urepo run test
```

Commit the files, and push them to `main`. When the check of `main` passes, the Deploy workflow deploys each project to `dev`. Deploy them to `qa` with `urepo deploy all@qa`. After that deploy job runs, deploy them to `prod` with `urepo deploy all@prod`. This page calls that commit `8d2c7f0`.

## 2. Change c

Edit `c/index.html`, and run the tests:

```text
$ urepo run test
c:test   ran      3s   index.html changed
a:test   cached
b:test   cached
d:test   cached
```

Only the tests of `c` run. The other tasks are cached.

Open a pull request. Its check, the workflow `check.yml`, runs the same tasks, for `c` only. Merge it. The merge is commit `3e1f0c2`. urepo builds `c` one time, and deploys it to `dev`:

```text
$ urepo deploy
project   dev       qa                   prod
a         8d2c7f0   8d2c7f0              8d2c7f0
b         8d2c7f0   8d2c7f0              8d2c7f0
c         3e1f0c2   8d2c7f0   1 behind   8d2c7f0   1 behind
```

`1 behind` says that one commit on `main` changes `c` since the commit that the environment runs.

## 3. Deploy c to qa and prod

Deploy `c` to `qa`:

```text
$ urepo deploy c@qa
c@qa goes from 8d2c7f0 to 3e1f0c2, which dev runs. Requested.
```

The Deploy workflow runs the request. After the deploy job of `qa` runs, deploy `c` to `prod`:

```text
$ urepo deploy c@prod
c@prod goes from 8d2c7f0 to 3e1f0c2, which qa runs. Requested.
```

`qa` gets the build that `dev` runs, and `prod` gets the build that `qa` runs. urepo does not build `c` again.

## 4. Change a and d

In one commit, add a tax rate to `d/prices.py`, and use it in `a/app.py`. Run the tests:

```text
$ urepo run test
d:test   ran      4s   prices.py changed
a:test   ran      9s   app.py changed
b:test   ran      8s   needs d
c:test   cached
```

The tests of `b` run too, because `b` needs `d`. When a change to `d` breaks `b`, you see it before the merge.

Merge the change as commit `7b9d4a5`. urepo builds `a` and `b`, because both hold `d`. It deploys both to `dev`:

```text
$ urepo deploy
project   dev       qa                   prod
a         7b9d4a5   8d2c7f0   1 behind   8d2c7f0   1 behind
b         7b9d4a5   8d2c7f0   1 behind   8d2c7f0   1 behind
c         3e1f0c2   3e1f0c2              3e1f0c2
```

## 5. Deploy a only

Deploy `a` to `qa`:

```text
$ urepo deploy a@qa
a@qa goes from 8d2c7f0 to 7b9d4a5, which dev runs. Requested.
```

After the deploy job of `qa` runs, deploy `a` to `prod`:

```text
$ urepo deploy a@prod
a@prod goes from 8d2c7f0 to 7b9d4a5, which qa runs. Requested.
```

After the deploy job of `prod` runs, see the result:

```text
$ urepo deploy
project   dev       qa                   prod
a         7b9d4a5   7b9d4a5              7b9d4a5
b         7b9d4a5   8d2c7f0   1 behind   8d2c7f0   1 behind
c         3e1f0c2   3e1f0c2              3e1f0c2
```

`b` keeps its old build in `qa` and `prod`, with the old `d` inside. urepo shows that `b` is one commit behind, so you do not forget the new `d`.

## 6. Change b, and deploy it

Edit `b/app.py`, and run the tests:

```text
$ urepo run test
b:test   ran      8s   app.py changed
a:test   cached
c:test   cached
d:test   cached
```

Merge the change as commit `a4c2e88`. urepo builds `b` and deploys it to `dev`. Now `b` is two commits behind in `qa` and `prod`:

```text
$ urepo deploy
project   dev       qa                   prod
a         7b9d4a5   7b9d4a5              7b9d4a5
b         a4c2e88   8d2c7f0   2 behind   8d2c7f0   2 behind
c         3e1f0c2   3e1f0c2              3e1f0c2
```

Deploy `b` to `qa`. The deploy carries both commits, and lists them:

```text
$ urepo deploy b@qa
b@qa goes from 8d2c7f0 to a4c2e88, which dev runs. Requested.
  7b9d4a5   changes d
  a4c2e88   changes b
```

## Next steps

- [Environments](guides/environments.md): approve a deploy, make a rollback, and force a hotfix.
- [Tasks](guides/tasks.md): add a task, and learn why a task runs again.
- [CI](guides/ci.md): split slow tests over several jobs, and share the cache with every laptop.
