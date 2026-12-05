# Fixtures

`cargo-metadata.json` is the output of

```bash
cargo metadata --format-version 1 --no-deps
```

run with cargo 1.94.0 (85eff7c80 2026-01-15) in a real Cargo workspace of four crates, one of which has a dependency, a build dependency and a development dependency on others. Nothing is trimmed. Only the absolute path of the workspace, which began with the folder it was recorded in, is rewritten to `/work`.
