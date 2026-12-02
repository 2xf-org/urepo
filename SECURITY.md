# Security

## Reporting a vulnerability

Report a vulnerability in private, through [the form on GitHub](https://github.com/2xf-org/urepo/security/advisories/new). Please don't open a public issue for it. You should get an answer within a week.

A report is most useful with the urepo version, the operating system, and a small workspace (a `urepo.toml` and the commands you ran) that shows the problem.

## What counts

urepo decides what runs, what is reused from the store, and what is released, so these are in scope:

- a result from the store that a task with different declared inputs receives;
- a record under the trusted prefix of the store that a pull request's job could write;
- a release that is applied without its gates passing;
- a secret that reaches a key, a record, a log or the shared store.

Out of scope: a task that reads a file it does not declare, which the specification's canary reports, and a workspace whose own commands are hostile.

## Supported versions

Fixes go into the newest release.
