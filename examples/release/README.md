# harbor

A workspace with three projects and three environments. `ledger` and `gateway` depend on `messages`. `dev` releases every passing commit, and `qa` and `prod` release what someone requests. The release of `gateway` to `prod` bundles its routes in a checkout of the commit first, prints a plan, and runs on its own runner.

[Releases](../../docs/concepts/releases.md) uses this workspace, and `crates/cli/tests/suite/examples.rs` verifies that `urepo` loads it.

```bash
urepo config show
urepo project show gateway
urepo run test --dry-run
```

Commands that read GitHub (`urepo release status`, `urepo release plan`) require a GitHub token and repository.
