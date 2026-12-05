# Pulumi

`deploy = "pulumi"` runs `pulumi up` on the stack of each environment. It makes no build. So each environment runs the Pulumi program of the commit that it deploys.

```toml
[project.infra]
deploy = "pulumi"
```

## Run

urepo uses the stack with the name of the environment. A deploy of `infra@qa` runs `pulumi up` on the stack `qa`, at the commit of the deploy.

The two [rules of a deploy](environments.md#the-two-rules) stay the same. `qa` takes a commit only when `dev` ran it.

## A roll back has no build to restore

To roll back, deploy an older commit, as for any other project:

```sh
urepo deploy infra@prod --commit 8d2c7f0
```

Other deploy extensions restore the build that the environment ran before. Pulumi has no build. So a roll back runs the Pulumi program of the older commit against the infrastructure of today. Pulumi decides what that changes. The result can differ from the infrastructure that the older commit made.

`deploy = "pulumi"` has no keys of its own.
