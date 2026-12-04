# tally

A workspace of three projects whose tasks need only `sh`. `lib` sorts a list of words, `app` counts the sorted words, and `docs` adds the list to a page. The workspace root is also a project, with one task that checks the scripts in `scripts/`.

[The tutorial](../../docs/tutorial.md) makes this workspace step by step. `crates/cli/tests/suite/examples.rs` runs it with `urepo`.

```bash
urepo run build
urepo run lint
urepo task list
```

| Task | Shows |
| --- | --- |
| `lib:build` | `inputs` and `outputs` |
| `lib:test` | `after` in the same project |
| `app:build` | `after = ["^build"]`, and a task that reads the output of a different project |
| `app:show` | `cache = false` |
| `docs:build` | `after = ["lib:build"]`, which names a task of a different project |
| `tally:lint` | A task of the root project |
