# Pulumi

`deploy = "pulumi"` runs `pulumi up` on the stack of each environment. Each environment runs the Pulumi program of the commit that it deploys. When the project has a `build` task, urepo runs it first, and keeps its outputs with the build.

```toml
[project.infra]
deploy = "pulumi"
```

Pin `pulumi` in [`[tools]`](tools.md). urepo uses that version.

## Run

The folder of the project holds `Pulumi.yaml`. urepo uses the stack with the name of the environment, and makes the stack the first time. A deploy of `infra@qa` runs `pulumi up --refresh` on the stack `qa`, at the commit of the deploy.

Put these secrets in each environment on GitHub:

| Secret | Meaning |
| --- | --- |
| `PULUMI_BACKEND_URL` | Where Pulumi keeps the state of its stacks |
| `PULUMI_CONFIG_PASSPHRASE` | The passphrase of the stack |

The two [rules of a deploy](environments.md#the-two-rules) stay the same. `qa` takes a commit only when `dev` ran it.

## See what a deploy changes

`--dry-run` shows the preview of Pulumi, and changes nothing:

```text
$ urepo deploy infra@qa --dry-run
infra@qa can go from 8d2c7f0 to 3e1f0c2, which dev runs.
  Previewing update (qa)

       Type                      Name   Plan
   ~   cloudflare:index:Record   www    update

  Resources:
      ~ 1 to update
      2 unchanged
```

## A rollback has no build to restore

For a rollback, deploy an older commit, as for any other project:

```sh
urepo deploy infra@prod --commit 8d2c7f0
```

Other deploy extensions restore the image or the files that the environment ran before. Pulumi has no image. So a rollback runs the Pulumi program of the older commit against the infrastructure of today. Pulumi decides what that changes. The result can differ from the infrastructure that the older commit made.

Before a rollback, run it with `--dry-run`, and read the preview.

`deploy = "pulumi"` has no keys of its own.
