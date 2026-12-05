# Railway

`deploy = "railway"` builds one image of a project for each commit. Each environment then sets its Railway service to that image, and waits until Railway reports it healthy.

```toml
[project.a]
deploy = "railway"
```

## Build

urepo builds the image from `<folder of the project>/Dockerfile`, with [`{context}`](builds.md#build-with-your-own-commands) as the build folder. The image goes to the registry of the forge. On GitHub, that is `ghcr.io/<owner>/<repository>/<project>`.

urepo records the image by its content, so a tag that moves cannot change what an environment gets. The registry keeps the image.

## Run

A Railway token belongs to one Railway environment. So the secrets of each GitHub environment say which Railway environment it is. In that environment, urepo uses the service with the name of the project.

Put `RAILWAY_TOKEN` in the secrets of each environment on GitHub. A private image needs credentials on Railway to pull it. Put its token in `RAILWAY_REGISTRY_TOKEN`.

## Keys

Write the keys in a `[project.<name>.deploy]` table, with `use = "railway"`:

```toml
[project.a.deploy]
use     = "railway"
service = "acme-api"
```

| Key | Default | Meaning |
| --- | --- | --- |
| `service` | The name of the project | The Railway service |
| `image` | The registry of the forge | The image to build and push |
| `dockerfile` | `<folder of the project>/Dockerfile` | The Dockerfile of the image |
