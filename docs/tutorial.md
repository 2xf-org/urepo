# Tutorial

In this tutorial, you add urepo to the repository `acme`. Then you follow three changes from your editor to `prod`. You see that urepo tests only what a change touches, and deploys each project by itself.

You need:

- urepo. The [README](../README.md#install) shows how to install it.
- A copy of [`examples/acme`](../examples/acme) in a GitHub repository, and a login of `gh`.
- The secrets of Railway and Cloudflare in the GitHub environments `dev`, `qa`, and `prod`. See [Railway](guides/railway.md) and [Cloudflare Workers](guides/wrangler.md).

## The repository

`acme` has four projects:

```text
acme/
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

`a` and `b` are Python services. `c` is a website. `d` is a Python package. `a` and `b` use `d`, and each one says so in its manifest:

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

Open `urepo.toml`, and make it say what you decide. Pin the tools, name the tasks that a pull request must pass, and say how each service is deployed:

```toml
# urepo.toml
name         = "acme"
urepo        = "202701.1.0"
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

Run `urepo init` again. It writes the deploy workflow, and it says which two rules to set on GitHub. [Only main deploys](guides/environments.md#only-main-deploys) tells you why.

Install the pinned tools:

```text
$ urepo install
node     24.18.0   installed
python   3.11.14   ready
uv       0.10.9    ready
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

Commit the files, and push them to `main`. The rest of this tutorial starts when `dev`, `qa`, and `prod` run commit `8d2c7f0` of each project.

## 2. Change c

Edit `c/index.html`, and run the tests:

```text
$ urepo run test
c:test   ran      3s   index.html changed
a:test   cached
b:test   cached
d:test   cached
```

Only the tests of `c` run. The other results come from the cache.

Open a pull request. Its check runs the same tasks, for `c` only. Merge it. The merge is commit `3e1f0c2`. urepo builds `c` one time, and deploys it to `dev`:

```text
$ urepo deploy
project   dev       qa                   prod
a         8d2c7f0   8d2c7f0              8d2c7f0
b         8d2c7f0   8d2c7f0              8d2c7f0
c         3e1f0c2   8d2c7f0   1 behind   8d2c7f0   1 behind
```

## 3. Deploy c to qa and prod

Deploy `c` to `qa`, and then to `prod`:

```text
$ urepo deploy c@qa
c@qa goes from 8d2c7f0 to 3e1f0c2, which dev runs. Requested.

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

Deploy `a` to `qa` and `prod`, and see the result:

```text
$ urepo deploy a@qa
a@qa goes from 8d2c7f0 to 7b9d4a5, which dev runs. Requested.

$ urepo deploy a@prod
a@prod goes from 8d2c7f0 to 7b9d4a5, which qa runs. Requested.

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

- [Environments](guides/environments.md): approve a deploy, roll back, and force a hotfix.
- [Tasks](guides/tasks.md): add a task, and learn why a task runs again.
- [CI](guides/ci.md): split slow tests over several jobs, and share the cache with every laptop.
