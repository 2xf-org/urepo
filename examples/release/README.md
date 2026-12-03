# harbor

A workspace with three projects, three environments, and one contract. `ledger` and `gateway` depend on `messages`, and the `ledger-gateway` contract binds them to `messages/**`. `gateway` releases to multiple instances in two waves inside a weekend window, bracketed by two tasks of `ledger`.

[Releases and contracts](../../docs/concepts/releases.md) use this workspace (see [contracts](../../docs/concepts/releases.md#contracts)), and `crates/cli/tests/suite/examples.rs` verifies that `urepo` loads it.

```bash
urepo config show
urepo project show gateway
urepo run test --dry-run
```

Commands that read GitHub (`urepo release status`, `urepo release plan`) require a GitHub token and repository.
