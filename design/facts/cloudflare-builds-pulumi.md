# Facts: Cloudflare builds and Pulumi for 2xf

Read on 2026-12-05 from a checkout of 2xf (read only), its GitHub runs, and the Cloudflare and GitHub docs. Paths are relative to the 2xf root.

## Answer

### 1. How each Worker site is built and deployed today

All four sites are SvelteKit with `adapter-static`, prerendered, served by an assets-only Worker (no `main` script). The environment is chosen by wrangler `--env`. Without a `name` in `env.<x>`, wrangler names the Worker `<name>-<env>`.

| Site | `[release]` | Build script | Worker dev / qa / prod | Hosts (custom domains) |
| --- | --- | --- | --- | --- |
| 2xf.org | `apps/2xf.org/urepo.toml:12-14` | `vite build && site-cards org` | `2xf-org-dev` / `2xf-org-qa` / `2xf` | dev.2xf.org, qa.2xf.org, 2xf.org |
| 2xf.design | `apps/2xf.design/urepo.toml:12-14` | `vite build && site-cards design` | `2xf-design-dev` / `-qa` / `2xf-design` | dev., qa., 2xf.design |
| 2xf.dev | `apps/2xf.dev/urepo.toml:12-14` | `vite build && site-cards dev` | `2xf-dev-dev` / `-qa` / `2xf-dev` | dev., qa., 2xf.dev |
| 2xf.fund | `apps/2xf.fund/urepo.toml:8-10` | `vite build && site-cards fund` | `2xf-fund-dev` / `-qa` / `2xf-fund` | dev., qa., 2xf.fund |

- Each `[release]` is `prepare = ["<site>:build"]` and `apply = "cd <dir> && npx --yes wrangler@4.170.0 deploy --env {environment} --message 'urepo releases {commit}'"`. So today each environment builds again.
- Each `wrangler.jsonc` (for example `apps/2xf.org/wrangler.jsonc:6-20`): `name`, `account_id`, `workers_dev: false`, `preview_urls: false`, `assets.directory: "./build"`, `html_handling: "auto-trailing-slash"`, `not_found_handling: "404-page"`, and `env.{dev,qa,prod}.routes` with `custom_domain: true`. Only `prod` sets `name`. No `build.command`, no `vars`, no `main`.
- 2xf.org's prod Worker is `2xf`, not `2xf-org` (`apps/2xf.org/wrangler.jsonc:19`).
- Proof of names: run 47486121915 (all@qa) prints `Uploaded 2xf-org-qa`, `Uploaded 2xf-fund-qa`, `Uploaded 2xf-design-qa`, each with `Total Upload: 0.31 KiB`, so only the asset manifest stub is a script.

### 2. Does a build read an environment?

No. One build serves all three environments, for each of the four sites.

- No `$env/static/*`, `$env/dynamic/*`, `PUBLIC_*`, `VITE_*`, `process.env` or `platform.env` in the site sources or `packages/sites` (grep over `src/`, `vite.config.ts`, `*.ts/*.js/*.svelte`, without `node_modules`, `build`, `.svelte-kit`).
- The only `import.meta.env` is `import.meta.env.DEV` in `packages/sites/src/Frame.svelte:55`. It picks dev-server links (`localhost`) against production links. A `vite build` always gives `DEV = false`, in every environment.
- Absolute URLs are fixed constants, the production domains: `packages/sites/src/index.ts:44,53,62,71,81` (`https://2xf.org` and so on). `sitemap.xml` and `robots.txt` are prerendered from `SITE.url` (`apps/2xf.org/src/routes/sitemap.xml/+server.ts:5-9`, `robots.txt/+server.ts:5-9`; the same in the other three sites). So `dev.2xf.org/robots.txt` names the prod sitemap. That is the same bytes in each environment, not a difference.
- `adapter-static` takes no environment option (`apps/2xf.org/vite.config.ts:9`, `apps/2xf.dev/vite.config.ts:8`, `apps/2xf.fund/apps/site/vite.config.ts:8`, `apps/2xf.design/vite.config.ts:17-22`).
- `version.pollInterval` comes from a constant. SvelteKit's `version.name` defaults to the build time, which is per build, not per environment.
- `apps/2xf.design/scripts/shots.ts:13` reads `SHOTS_URL`, but only the `shots` script, not `build`.

Verdicts: 2xf.org, 2xf.design, 2xf.dev, 2xf.fund: "one build serves all three environments". No change is needed.

### 3. Deploy built files with no second build

Yes. For an assets-only Worker, `wrangler deploy` uploads `assets.directory` as it is. It runs a build only when the config has `build.command` ("This command will be run as part of `wrangler dev` and `npx wrangler deploy`", developers.cloudflare.com/workers/wrangler/custom-builds/). The 2xf configs have none.

Command, in the project folder, after urepo puts the kept files back:

```
npx --yes wrangler@4.170.0 deploy --env dev --assets ./build --message "urepo deploys <commit>" [--var KEY:VALUE ...]
```

- `--env`: "Perform on a specific environment". It selects the Worker name and routes in `env.<name>`.
- `--assets`: "Folder of static assets to be served". It overrides `assets.directory`, so kept files can be put back anywhere.
- `--var KEY:VALUE`: "The value will always be passed as a string to your Worker". Per-environment vars can also live in `env.<name>.vars`. Both act at deploy, not build.
- `--no-bundle`: "Skip Wrangler's build steps". It matters only for a Worker with a `main` script: build once with `wrangler deploy --dry-run --outdir <dir>`, keep `<dir>`, then deploy it with `--no-bundle`.
- Source: developers.cloudflare.com/workers/wrangler/commands/workers/.

### 4. Where kept build files live

Recommend the S3 bucket of `[cache]` (2xf: R2 `2xf-state`, `.urepo/urepo.toml:22-26`), under a prefix such as `builds/<project>/<digest>.tar.zst`.

- GitHub Actions artifacts: default 90 days. A private repository can set 1 to 400 days, a public one 1 to 90 (docs.github.com, "Configuring the retention period ... artifacts and logs"). 2xf is PRIVATE. `actions/download-artifact` can read another run with `run-id` and a token. Artifacts expire by age, not by use, so "the build prod runs" can vanish. They also do not exist on a laptop.
- Actions cache: entries unused for 7 days are removed, with a 10 GB cap. Not fit.
- Workers versions: `wrangler versions upload` then `wrangler versions deploy <id>`. A version belongs to one Worker script. The API path is `/accounts/{id}/workers/scripts/{script_name}/versions`, and `versions deploy` takes `--name` of one Worker. dev, qa and prod are separate Workers (`2xf-org-dev`, `2xf-org-qa`, `2xf`), so a version uploaded to dev cannot be deployed to qa. Versions also expire after 30 days unless deployed or in the latest 100 (developers.cloudflare.com/workers/configuration/versions-and-deployments/).
- The bucket works from CI and a laptop, has no expiry by age if urepo controls it, and urepo already holds keys for it.
- Danger: `2xf-state` has a lifecycle rule that deletes every object 90 days after upload (`apps/2xf.cloud/docs/guides/releasing.md`, Setup step 1). A prod build older than 90 days and its rollback would be deleted. Kept builds need a prefix outside that rule, or urepo must copy the object again (a new upload date) when an environment takes it.
- Retention: after each successful `run`, keep the set of builds that any environment runs now, plus the build each environment ran before. Delete other kept files of that project. Sizes are small: 51 to 860 files per site.

### 5. Verify

A plain `GET https://<host>/` and a 2xx status. The host is each `pattern` in `env.<environment>.routes` of the wrangler config (`custom_domain: true`, so the pattern is the whole host). For a Worker with `workers_dev: true` and no routes, the host is `<worker>.<subdomain>.workers.dev`, which needs an API call. Checked today: dev.2xf.org, qa.2xf.org, 2xf.org, dev.2xf.design, dev.2xf.dev, dev.2xf.fund and 2xf.fund return 200. dev.2xf.cloud returns 302 (Cloudflare Access), so 2xf.cloud must verify on `https://api.dev.2xf.cloud/healthz` (`health: /healthz` in `apps/2xf.cloud/apps/tool/iac/cloud.yaml:50`). A new deploy can be served by an edge for a few seconds after `wrangler deploy` returns, so verify needs a short retry.

### 6. Pulumi for 2xf.cloud

- Stack per environment: `dev`, `qa`, `prod`. Pulumi project `2xf-cloud` (`apps/2xf.cloud/infra/Pulumi.yaml:1`), so the run log names `2xf-cloud-dev`. The program reads `environments.<stack>` from `apps/2xf.cloud/apps/tool/iac/cloud.yaml` (`infra/index.ts:51-55`).
- Backend: DIY S3 on R2, `PULUMI_BACKEND_URL=s3://2xf-pulumi?endpoint=${{ vars.UREPO_STORE_ENDPOINT }}&region=auto` (`.urepo/github/release-env.yml:8`). Secrets provider: passphrase.
- Order (`apps/2xf.cloud/tools/release.sh:20-38`): first build `infrastructure/railway` (the Pulumi provider package, `apps/2xf.cloud/urepo.toml:50`). Then `pulumi install`, `pulumi stack select <env> --create`, `pulumi up --refresh --yes --skip-preview`. It makes the Railway bucket, services, variables, domains, Cloudflare Access and DNS. Then `railway up --ci` for cloud-control, cloud-gateway, cloud-delivery, cloud-web and cloud-site in parallel. Railway environments are `development`, `qa`, `production`. `railway up` uploads the source and Railway builds the Dockerfile, so today each environment builds again.
- Secret names in GitHub environments dev, qa, prod (all present, set 2026-12-05): `CLOUDFLARE_API_TOKEN`, `PULUMI_CONFIG_PASSPHRASE`, `PULUMI_STATE_ACCESS_KEY_ID`, `PULUMI_STATE_SECRET_ACCESS_KEY`, `RAILWAY_TOKEN`. Environment `main`: `UREPO_STORE_TRUSTED_ACCESS_KEY_ID`, `UREPO_STORE_TRUSTED_SECRET_ACCESS_KEY`. Repository secrets: `UREPO_STORE_ACCESS_KEY_ID`, `UREPO_STORE_SECRET_ACCESS_KEY`. Variables: `UREPO_STORE_REGION`, `UREPO_STORE_ENDPOINT`. Also `CLOUD_SECRET_KEY` on Railway, which a human sets (`infra/README.md:12`).
- `adopt` ids: filled in `Pulumi.dev.yaml`, `Pulumi.qa.yaml`, `Pulumi.prod.yaml`. `app` and `policy` are empty in dev and qa on purpose ("none exists yet").
- Branch policy: each environment must accept only `main` before the first deploy (see `github.md`, Answer 5).
- Still missing: secrets and ids exist. The last two dev runs (47489125444, 47490049020) ran `pulumi up`, created 7 resources, imported 4, and then failed at `infra/index.ts:72`: `add the github identity provider in Zero Trust first`. The owner must add the GitHub identity provider in Cloudflare Zero Trust (or `cloud.access.idp` must match the type that exists). No `railway up` has run yet, and `CLOUD_SECRET_KEY` per stage is not checked.

### 7. First real deploy target to `dev`

2xf.org. It is one page (11 source files, 53 built files, build about 16 s in run 47486121915). The urepo project is only the site, while the `2xf.fund` project also holds Rust and Python crates, so its checks and triggers are much larger. Its dev Worker `2xf-org-dev` follows the `<name>-<env>` rule, it has no vars or secrets other than the Cloudflare token, and dev.2xf.org answers 200 today, so verify can be compared. 2xf.design (860 files) and 2xf.dev (433 files) are larger. Its only odd point, the prod name `2xf`, does not touch `dev`.

## What the extensions do

`deploy-wrangler`, in the project folder:

```
build:  urepo run build <project>                      # the build task; outputs = ["build"]
        tar the directory of assets.directory (or --assets) -> builds/<project>/<digest> in the [cache] bucket
run:    fetch builds/<project>/<digest> -> <tmp>/assets
        npx --yes wrangler@<pinned> deploy --env {environment} --assets <tmp>/assets --message "urepo deploys {commit}"
        # refuse when the wrangler config has build.command or main without --no-bundle input
        # after wrangler deploy returns: GET https://<pattern>/ for each env.{environment}.routes[].pattern, expect 2xx, retry up to 30 s
verify: the project's own command, if it has one
```

`deploy-pulumi`, in the folder of `Pulumi.yaml`:

```
build:  nothing kept; the `build` tasks of the projects it needs come from the cache at run
run:    pulumi install --non-interactive
        pulumi stack select {environment} --create --non-interactive
        pulumi up --refresh --yes --skip-preview --non-interactive --message "urepo deploys {commit}"
verify: the project's own command, if it has one
```

## Keys and secrets

- Default by name for wrangler: no keys. urepo passes `--env {environment}`, and the wrangler config names the Worker and its routes. That covers all four 2xf sites, including prod `2xf`.
- Default by name for pulumi: the stack named like the environment, in the folder that has `Pulumi.yaml` (the project folder, or `infra/`).
- Minimal keys:

```toml
[project."2xf.fund".deploy]
use    = "wrangler"
dir    = "apps/site"        # folder of wrangler.jsonc when it is not the project folder

[project."2xf.cloud".deploy]
use    = "pulumi"
dir    = "infra"
verify = "curl -fsS https://api.{environment}.2xf.cloud/healthz"   # prod host differs; see Not known
```

- Secrets, in the GitHub environment of the same name: wrangler needs `CLOUDFLARE_API_TOKEN` (and `CLOUDFLARE_ACCOUNT_ID` unless the config has `account_id`). Pulumi needs `PULUMI_CONFIG_PASSPHRASE`, the backend URL and its keys (`PULUMI_STATE_ACCESS_KEY_ID`, `PULUMI_STATE_SECRET_ACCESS_KEY` as `AWS_*`), plus what the program reads (`CLOUDFLARE_API_TOKEN`, `RAILWAY_TOKEN`).

## Not applied

- A `dir` key for the folder of `wrangler.jsonc` or `Pulumi.yaml` when it is not the project folder. The design has no such key.
- A default `verify` for each deploy extension. In the design, `run` waits until the host reports the deploy healthy, and `verify` is the project's own command. The GET of each route above is part of `run`.
- `pulumi` Build: "Run first takes the `build` of each project that the program needs". 2xf.cloud's program needs `infrastructure/railway:build`.
- One project that needs more than one deploy in order. 2xf.cloud runs Pulumi, then five Railway services. Either `deploy` takes a list, or `infra` and each service are their own projects, and a deploy follows the order of `needs`.

## Not known

- Whether `--no-bundle` also skips `build.command` (docs say only "Skip Wrangler's build steps"). It does not matter for 2xf.
- Whether `wrangler versions deploy` would refuse, or misbehave, with a version id from another Worker (docs and API path say a version belongs to one script; not tested).
- The prod health host of 2xf.cloud: `api.2xf.cloud`, while dev and qa are `api.<env>.2xf.cloud`, so one `{environment}` template does not fit prod.
- Whether `CLOUD_SECRET_KEY` is set on each stage's Railway services.
- Which identity provider type exists in Zero Trust today, and whether `cloud.access.idp` names the right type.
- Whether Railway can deploy a prebuilt image per environment without changing `release.sh` (today `railway up` builds per environment).
