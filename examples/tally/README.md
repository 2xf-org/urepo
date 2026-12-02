# tally

A workspace of three projects whose tasks need only `sh`: `lib` sorts a word list, `app` counts the sorted words, and `docs` joins the list to a page. The root is also a project, with one task checking the scripts under `scripts/`.

[The tutorial](../../docs/tutorial.md) builds this workspace step by step, and `crates/cli/tests/suite/examples.rs` runs it with `urepo`.

```bash
urepo run build
urepo run lint
urepo task graph
```

| Task | Demonstrates |
| --- | --- |
| `lib:build` | `inputs` and `outputs` |
| `lib:test` | Same-project `after` |
| `app:build` | `after = ["^build"]` and reading another project's output |
| `app:show` | `cache = false` |
| `docs:build` | Cross-project `after = ["lib:build"]` |
| `tally:lint` | Root project task |
