# Railway facts for `urepo-deploy-railway`

Checked on 2026-12-05. Railway CLI 5.62.1. The GraphQL schema was read by introspection, with no token:
`curl -s https://backboard.railway.com/graphql/v2 -H 'content-type: application/json' -d '{"query":"{ __type(name:\"ServiceInstanceUpdateInput\"){ inputFields{ name } } }"}'`.
No call changed state.

## Answer

**1. Make a service run a prebuilt image.** A service whose source is an image (`source.image`) pulls that image and runs it. Railway does not build it.
- API, one environment: `serviceInstanceUpdate(serviceId, environmentId, input: ServiceInstanceUpdateInput!)`. The input has `source: ServiceSourceInput { image, repo }` and `registryCredentials: { username, password }` (introspection). The same settings go through `environmentPatchCommit(environmentId, patch: EnvironmentConfig, commitMessage, skipDeploys: Boolean)`. In that patch, the path is `services.<serviceId>.source.image` and `services.<serviceId>.deploy.registryCredentials` ([environment.schema.json](https://backboard.railway.com/schema/environment.schema.json)). 2xf's own Pulumi provider for Railway already uses this call.
- Start the deploy: `serviceInstanceDeployV2(serviceId, environmentId, commitSha)` returns a deployment id. `serviceInstanceDeploy` and `serviceInstanceRedeploy` return only a Boolean. `deploymentRedeploy(id, usePreviousImageTag)` repeats an old deployment. `environmentTriggersDeploy(input: {projectId, environmentId, serviceId})` "Deploys all connected triggers for an environment" (descriptions from introspection). [Manage deployments](https://docs.railway.com/integrations/api/manage-deployments.md) documents only redeploy, rollback, and `environmentTriggersDeploy`.
- Digest: no Railway doc mentions `@sha256`. Community answers on Station say that the image source accepts `ghcr.io/org/app@sha256:…` and pulls that digest unchanged ([thread](https://station.railway.com/questions/docker-image-digest-pinning-across-envir-b7bc22aa)). The Railway guide uses tags and `railway redeploy` ([guide](https://railway.com/guides/private-container-registry.md)).
- CLI: `railway up` uploads the folder, and Railway builds it ("Upload and deploy project from the current directory", `railway up --help`). `railway deploy` deploys a template ([cli](https://docs.railway.com/cli.md)). `railway redeploy [--from-source]` deploys again. `railway service source connect --image <IMAGE> --service S --environment E` sets the image source. No CLI command sets the source and returns a deployment id. So use the API.
- Config as code: all of it is deprecated (`railway.json` and `railway.toml`). "Existing Config as Code files stop being read on 2027-01-01 (hard cutoff)", and "New services cannot opt into Config as Code". It is replaced by Infrastructure as Code, `.railway/railway.ts`, which `railway config plan` / `railway config apply` or the `railwayapp/config` GitHub Action applies. "Railway doesn't read `.railway/` during deploys" ([IaC](https://docs.railway.com/infrastructure-as-code.md), [config as code](https://docs.railway.com/reference/config-as-code)). Neither format says how to set an image by digest. urepo must not depend on either.

**2. Identifiers and token.** A **project token** is "scoped to a specific environment within a project". It goes in the header `Project-Access-Token`, not `Authorization: Bearer`. Account and workspace tokens use Bearer ([API](https://docs.railway.com/integrations/api.md)). The token itself answers `query { projectToken { projectId environmentId environment { name } } }` (documented, and the type has these fields). So the file needs no project id and no environment id. `project(id){ services { edges { node { id name } } } }` gives the service id by name. A 2xf CI run sent this query with a project token and created services with it. With a project token, **the token chooses the Railway environment.** urepo does not need to match the environment name.

**3. Finished and healthy.** Poll `deployment(id){ status }`. `DeploymentStatus` = `INITIALIZING QUEUED WAITING BUILDING DEPLOYING SUCCESS FAILED CRASHED REMOVING REMOVED SKIPPED SLEEPING NEEDS_APPROVAL` (introspection). When the service has `healthcheckPath`, "Only then will the new deployment be made active and the previous deployment inactive". The default timeout is 300 s, and a deploy that does not answer 2xx in time "will be marked as failed". Railway checks the path only at deploy time ([healthchecks](https://docs.railway.com/deployments/healthchecks.md)). Without `healthcheckPath`, `SUCCESS` means only that the container started. For the reason of a failure, read `deploymentLogs(deploymentId, limit)` and `buildLogs(deploymentId, limit)`. Pull errors show in the build logs. `Deployment.diagnosis` and `Deployment.meta` are JSON scalars, and no doc describes them.

**4. Private GHCR.** Registry credentials are a Pro-plan feature ([private registries](https://docs.railway.com/builds/private-registries.md), [changelog 2024-04-12](https://railway.com/changelog/2024-04-12-private-registry-api.md)). For GHCR, use a GitHub token with `read:packages`; "Railway automatically handles the username configuration for GHCR". The guide warns against reusing CI's write token ([guide](https://railway.com/guides/private-container-registry.md)). Railway decrypts the credentials at each pull, and restarts and host moves pull again. So the job's short-lived `GITHUB_TOKEN` cannot be the pull token. A public GHCR package needs no credentials on any plan.

**5. 2xf today** (read only, nothing changed).
- `2xf.cloud` is one release today: `pulumi up` in its `infra` folder, then `railway up --ci` for five services in parallel. Railway builds each Dockerfile from the repository root, so each environment builds again. No image and no digest.
- The Pulumi program sets each service with `builder: DOCKERFILE`, `RAILWAY_DOCKERFILE_PATH`, and `healthcheckPath: /healthz`. A move to the image model needs the program to stop setting the builder and leave `source.image` to urepo.
- The Railway environments are `development`, `qa`, and `production`. The GitHub environments `dev`, `qa`, and `prod` each hold a `RAILWAY_TOKEN` project token.
- The Dockerfiles copy paths from the repository root, so `{context}` must keep each folder at its path from the root.
- The Railway workspace must be on Pro, or the packages must be public.

## What the extension does

All API calls go to `https://backboard.railway.com/graphql/v2` with `Project-Access-Token: $RAILWAY_TOKEN`.

`build` (once per commit, no Railway call):
1. `echo "$GITHUB_TOKEN" | docker login ghcr.io -u "$GITHUB_ACTOR" --password-stdin`. The job needs `packages: write`.
2. `docker buildx build --platform linux/amd64 -f {context}/<dockerfile> -t <image>:<commit> --push --metadata-file meta.json {context}`.
3. Record `<image>@<meta.json["containerimage.digest"]>` as the build.

`run` (once per environment):
1. `query { projectToken { projectId environmentId environment { name } } }`. Print the environment name.
2. `query($p:String!){ project(id:$p){ services { edges { node { id name } } } } }`. Find `<service>`. If it is not there, fail with the names that exist.
3. `mutation { environmentPatchCommit(environmentId:$e, patch:{services:{<sid>:{source:{image:"<image>@sha256:…"}, deploy:{registryCredentials:{username:"<actor>",password:$RAILWAY_REGISTRY_TOKEN}}}}}, commitMessage:"urepo deploys <project> <commit>", skipDeploys:true) }`. Leave out `registryCredentials` when that secret is not set.
4. `mutation { serviceInstanceDeployV2(serviceId:$s, environmentId:$e) }` returns the deployment id.
5. Every 5 s, `query { deployment(id:$d){ status } }` until it is not `INITIALIZING|QUEUED|WAITING|BUILDING|DEPLOYING`. Stop at `healthcheckTimeout` + 120 s. `SUCCESS` passes. Any other status fails, and the extension prints the last 100 lines of `buildLogs` and `deploymentLogs`. Never cancel the deployment.
6. `query { serviceInstance(environmentId:$e, serviceId:$s){ healthcheckPath source { image } latestDeployment { id status } } }`. It passes when `latestDeployment.id` is the deployment of step 4, `status` is `SUCCESS`, and `source.image` is the digest. Warn when `healthcheckPath` is empty, because then `SUCCESS` means only that the container started.

`verify` is the project's own command, if it has one.

## Keys and secrets

```toml
[project.a.deploy]
use     = "railway"
service = "acme-api"          # default: the project name
```

There are no ids and no environment key. The project token in each GitHub environment chooses the Railway project and environment, and the service is found by name in that project. Secrets live in each GitHub environment: `RAILWAY_TOKEN` (required, a project token of that environment) and `RAILWAY_REGISTRY_TOKEN` (only for a private image: a GitHub token with `read:packages`, which needs Railway Pro). CI pushes the image with the job's `GITHUB_TOKEN`.

Defaults with no key: the image is `ghcr.io/<forge owner>/<project>`, and the Dockerfile is `<project path>/Dockerfile` inside `{context}`.

## Not applied

- Keys `image` and `dockerfile`, for an image name or a Dockerfile other than the defaults. The design has only `service`.
- A way to deploy one project after another project that it does not build from. 2xf needs `infra` (Pulumi) to run before its services. The design orders a deploy only by the projects that a project needs.

## Not known

- Whether Railway keeps `@sha256:` exactly, from an index or a single manifest. Community answers say yes, and Railway's own Station replies say the docs do not cover it ([thread](https://station.railway.com/questions/private-docker-digest-source-graphql-pr-54fc88f1)).
- Whether `serviceInstanceDeployV2` with no `commitSha` deploys the image that `environmentPatchCommit(skipDeploys:true)` just set. The other option is `skipDeploys:false` and then finding the new deployment with `deployments(input:{serviceId, environmentId}, first:1)`. Test both on dev.
- Whether `registryCredentials` through `environmentPatchCommit` works with a project token. 2xf's own run used that call only for build settings and variables.
- The contents of `Deployment.meta` (for example `imageDigest`). If it had the pulled digest, `run` could check it.
- Whether the 2xf Railway workspace is on Pro, and whether 2xf's GHCR packages will be public.
- The cutoff date: Railway's IaC page says 2027-01-01. Earlier warnings said 2026-12-01.
