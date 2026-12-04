# harbor

A workspace with three projects and three environments. `ledger` and `gateway` depend on `messages`. `dev` releases each commit that passes its checks. `qa` and `prod` release the commits that a person requests. The release of `gateway` to `prod` first bundles its routes in a checkout of the commit. Then it prints a plan, and it runs on its own runner.

[Releases](../../docs/concepts/releases.md) uses this workspace. `crates/cli/tests/suite/examples.rs` makes sure that `urepo` loads it.

```bash
urepo config show
urepo project show gateway
urepo run test --dry-run
```

The commands that read GitHub, such as `urepo release status` and `urepo release plan`, need a GitHub token and a repository.
