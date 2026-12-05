# Security

## Reporting a vulnerability

Report a vulnerability in private, through [the form on GitHub](https://github.com/2xf-org/urepo/security/advisories/new). Do not open a public issue for it. You should get an answer within a week.

A report is most useful with the urepo version, the operating system, and a small repository (a `urepo.toml` and the commands you ran) that shows the problem.

## What counts

urepo decides which tasks run, which results it reuses from the cache, and which build an environment runs. These are in scope:

- a cached result that a task receives when what the task reads is different;
- a result in the shared cache that the job of a pull request can write;
- a deploy that goes when a rule of the deploys refuses it;
- a secret that reaches a result, a log, or the shared cache.
- a mark or a deploy that urepo trusts, written by a run that is not a run of its own workflows on `main`;
- a workflow that `urepo init` writes that gives a secret or a key of the bucket to a job that should not have it.

Out of scope: a task that reads a file that its project does not hold or name, and a repository whose own commands are hostile.

## Supported versions

Fixes go into the newest release.
