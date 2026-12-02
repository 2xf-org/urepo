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
| `open_pull_request.json` | `GitHub::open_pull_request` updating an existing release file |
| `open_pull_request_new_file.json` | `GitHub::open_pull_request` creating a new release file |
| `pull_request.json` | `GitHub::pull_request` and its reviews |
| `pull_request_absent.json` | `GitHub::pull_request` for a commit with no pull request |
| `team_member.json` | `GitHub::team_member` |

## Condition check exchanges (`tests/suite/github/conditions_recorded.rs`)

| File | Operation |
| --- | --- |
| `conditions_accounts.json` | `Conditions::account` and `Conditions::team_exists` |
| `conditions_denied.json` | `Conditions::rulesets` and `Conditions::installation` refused with 403 |
| `conditions_environments.json` | `Conditions::environments` |
| `conditions_file.json` | `Conditions::file` (`CODEOWNERS`) |
| `conditions_installations.json` | `Conditions::installation` |
| `conditions_no_rules.json` | `Conditions::rulesets` with neither ruleset nor branch protection |
| `conditions_repository.json` | `Conditions::repository` |
| `conditions_rulesets.json` | `Conditions::rulesets` with rulesets and branch protection |

## Refreshing from live GitHub

Replacing these files with live recordings requires a test repository with a GitHub App or token holding deployments, contents, pull requests, and actions write plus organization members read (and repository/organization administration read for conditions), a team and two accounts for reviews, and the generated `release.yml` workflow. Strip authorization tokens and record the date and API version in `provenance`.
