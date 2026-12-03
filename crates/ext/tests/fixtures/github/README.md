# Recorded exchanges with GitHub

Each file holds request/response `exchanges` for one operation of the `github` extension, named by `operation`. `tests/suite/github/replay.rs` replays them as a simulated service: unmatched requests and unused exchanges both fail the test.

Every file here is hand-written from GitHub's REST API documentation (version 2022-11-28) and has not been recorded against live GitHub, as stated in each file's `provenance` key.

Requests match on method, path, exact query string, and parsed JSON body. `Authorization` is omitted from recordings and verified separately.

## Release and check exchanges (`tests/suite/github/replay.rs`)

| File | Operation |
| --- | --- |
| `branch_head.json` | `GitHub::branch_head` |
| `comment_created.json` | `PullRequestComment::keep` when no comment carries the marker |
| `comment_updated.json` | `PullRequestComment::keep` when a comment carries the marker |
| `create_deployment.json` | `GitHub::create_deployment_record` and `GitHub::set_deployment_state` |
| `deployment_records.json` | `GitHub::deployment_records` across two pages |
| `deployment_records_empty.json` | `GitHub::deployment_records` when empty |
| `dispatch_release.json` | `GitHub::dispatch_release` |
| `failures.json` | Status handling: 401 unauthorized, 404 not found, 403/429 rate limited, 500 server error |
| `create_release_record.json` | `GitHub::create_release_record` |
| `release_records.json` | `GitHub::release_records`, with a record no run wrote |
| `release_run.json` | `GitHub::release_run` for the release workflow, another workflow, and no run |
| `team_member.json` | `GitHub::team_member` |

## Condition check exchanges (`tests/suite/github/conditions_recorded.rs`)

| File | Operation |
| --- | --- |
| `conditions_accounts.json` | `Conditions::account` and `Conditions::team_exists` |
| `conditions_denied.json` | `Conditions::rulesets` refused with 403 and `Conditions::environments` with 401 |
| `conditions_environments.json` | `Conditions::environments` |
| `conditions_file.json` | `Conditions::file` (`CODEOWNERS`) |
| `conditions_no_rules.json` | `Conditions::rulesets` with neither ruleset nor branch protection |
| `conditions_repository.json` | `Conditions::repository` |
| `conditions_rulesets.json` | `Conditions::rulesets` with rulesets and branch protection |

## Refreshing from live GitHub

Replacing these files with live recordings requires a test repository with a token holding deployments, contents, pull requests (for comments), and actions write plus organization members read (and repository administration read for conditions), a team and two accounts, and the generated `release.yml` workflow and a run of it. Strip authorization tokens and record the date and API version in `provenance`.
