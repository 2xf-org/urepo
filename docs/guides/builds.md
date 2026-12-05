# Builds

A build is a project at one commit, made ready to run: an image, or the files of a site. urepo makes one build of a project for each commit that changes it. Every environment runs that same build.

## Say how a project is built

`deploy` names the deploy extension of a project. The extension knows how to make a build, and how to make an environment run it:

```toml
[project.c]
deploy = "wrangler"
```

| `deploy` | Build, one time for each commit | Run, one time for each environment |
| --- | --- | --- |
| [`railway`](railway.md) | Builds one image | Sets the Railway service to the image |
| [`wrangler`](wrangler.md) | Runs the `build` task and keeps its files | Runs `wrangler deploy` with the kept files |
| [`pulumi`](pulumi.md) | Nothing | Runs `pulumi up` |

A project without `deploy` is not deployed. A package such as `d` is part of each build that holds it.

## Build with your own commands

A project can give its own commands in a `[project.<name>.deploy]` table:

```toml
[project.a.deploy]
build  = ["docker build -f {context}/a/Dockerfile -t ghcr.io/acme/a:{commit} {context}", "docker push ghcr.io/acme/a:{commit}"]
run    = "sh tools/deploy.sh a {environment} {commit}"
verify = "sh tools/smoke.sh a {environment}"
```

| Key | Runs | What it does |
| --- | --- | --- |
| `build` | One time for each commit | Makes what runs: an image in a registry, or the files of a site |
| `keep` | | Names the files that `build` makes and `run` needs. urepo keeps them with the build, and restores them |
| `run` | One time for each environment | Puts the build in one environment |
| `verify` | After each `run` | Checks that the environment works, such as with a smoke test. When it fails, the deploy fails |
| `secrets` | | Names the secrets of the forge that the deploy commands get, also with `use`. A deploy gets these and the secrets that its extension names |
| `after` | | Names the projects whose deploy to an environment ends before this deploy to that environment starts, such as `after = ["infra"]`. It makes no link: nothing is read, and nothing runs again |

To use the same commands for many projects, write them one time as a deploy extension. See [Extensions](extensions.md#a-deploy-in-the-file).

urepo puts these values in each command:

| Value | What urepo puts there |
| --- | --- |
| `{project}` | The name of the project |
| `{commit}` | The commit of the build |
| `{environment}` | The environment of the deploy |
| `{from}` | The commit that the environment ran before |
| `{context}` | A folder that holds what the build needs |

`{context}` holds the project, the projects that it needs, and the root files of their workspace, such as the lockfile. It also holds the manifest of each other member of that workspace. So a build with the locked versions works. Each folder keeps its path from the root of the repository. An image of `a` is built from `a` and `d`, and a change to `c` does not build it again.

## Rules of every build

- **A build knows nothing of an environment.** So one build runs in `dev`, `qa`, and `prod`. urepo gives the settings of an environment at `run`. When a `build` command names `{environment}`, urepo makes one build for each environment, and `urepo list` says so.
- **urepo knows a build by its content.** It notes the content of an image, or of the kept files. A tag that moves cannot change what an environment gets.
- **A build lives where urepo can find it again.** An image lives in its registry. Kept files live in the cache of the machine that made the build, and in the bucket of `[cache]` when the file has one. Do not put an expiry rule on that bucket. Without a bucket, a deploy on another machine makes the build again from its commit.
- **urepo keeps two builds for each environment:** the build that it runs, and the build before it. urepo makes an older build again from its commit.
- **The check and the deploy share the result of the `build` task.** On one machine, urepo makes the build one time, and restores its outputs.

To put a build in an environment, see [Environments](environments.md).
