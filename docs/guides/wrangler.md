# Cloudflare Workers

`deploy = "wrangler"` makes a build of a site from its `build` task. Each environment then runs `wrangler deploy --env <environment>` with the files of that build. It does not build again.

```toml
[project.c]
deploy = "wrangler"
```

## Build

urepo runs the `build` task of the project, or restores its cached outputs. It keeps the folder that `assets.directory` names in the wrangler config. That folder must be an output of the `build` task:

```toml
[project.c.task.build]
outputs = ["dist"]
```

The kept files live in the bucket of [`[cache]`](ci.md#share-the-cache-with-a-bucket). Do not put an expiry rule on that bucket.

## Run

The wrangler config of the project names the Worker of each environment:

```jsonc
// c/wrangler.jsonc
// The Worker of each environment is c-dev, c-qa, and c-prod.
{
  "name": "c",
  "assets": { "directory": "./dist" },
  "env": { "dev": {}, "qa": {}, "prod": {} }
}
```

urepo runs `wrangler deploy --env <environment>` in the folder of the project. Then it waits until Cloudflare reports the deploy as healthy. The file names no Cloudflare ids. Put the Cloudflare token in the secrets of each environment on GitHub.

`deploy = "wrangler"` has no keys of its own.
