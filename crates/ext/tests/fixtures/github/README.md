# Recorded exchanges with GitHub

Each file holds request/response `exchanges` for one operation of the `github` extension, named by `operation`. `tests/suite/github/replay.rs` replays them as a simulated service: unmatched requests and unused exchanges both fail the test.

Every file here is hand-written from GitHub's REST API documentation (version 2022-11-28) and has not been recorded against live GitHub, as stated in each file's `provenance` key.

Requests match on method, path, exact query string, and parsed JSON body. `Authorization` is omitted from recordings and verified separately.

## Release exchanges (`tests/suite/github/replay.rs`)

| File | Operation |
| --- | --- |
| `branch_head.json` | `GitHub::branch_head` |
| `dispatch_release.json` | `GitHub::dispatch_release`, with and without a waiver |
| `failures.json` | Status handling: 401 unauthorized, 404 not found, 403/429 rate limited, 500 server error |
| `live_commit.json` | `GitHub::live_commit` across two pages, and with no deployment |
| `newest_request.json` | `GitHub::newest_request` across two pages, and with no run |
| `record_release.json` | `GitHub::record_release` |
| `releases.json` | `GitHub::releases` across two pages |

## Refreshing from live GitHub

Replacing these files with live recordings requires a test repository with a token holding deployments, contents and actions write, and the generated `release.yml` workflow and a run of it. Strip authorization tokens and record the date and API version in `provenance`.
