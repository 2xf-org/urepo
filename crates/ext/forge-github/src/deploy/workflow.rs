//! The deploy workflow.
//!
//! It has one job for each environment, in their order, and each job runs in
//! the GitHub environment of the same name, so it gets only the secrets of
//! that environment. After a check of `main` passes, the job of the first
//! environment deploys every project that changed. The job of a later
//! environment with `auto` runs after the job before it, in the same run,
//! and deploys what that job made live. A request from a person, from the
//! form or from `urepo deploy`, is a run of its own, and only the job of its
//! environment, and the automatic jobs after it, deploy in it. No job asks
//! for another run, and no job can write the contents of the repository.
//! Each job puts back the task results that the check saved for each
//! deployed project, so a deploy uses the build of the check. The jobs of
//! one project and one environment wait in the queue of their concurrency
//! group, so a request that waits is never cancelled by a newer one. A job
//! that reaches its time limit, or is cancelled, can leave its deploy
//! running: the job `finish` ends such a deploy as `failed`, so the next
//! deploy of that project to that environment does not wait for it.

use std::fmt::Write as _;

use urepo_api::{Config, Environment, ForgeFile, Project};

use crate::fill;

/// The workflow, up to the list of environments of its form.
const HEAD: &str = r#"# urepo writes this file from urepo.toml. Do not change it.
name: Deploy

on:
  workflow_dispatch:
    inputs:
      project:
        description: Project
        required: true
        type: string
      environment:
        description: Environment
        required: true
        type: choice
        options:
"#;

/// The other events and the plan job, up to the first environment.
const PLAN: &str = r#"  repository_dispatch:
    types: [urepo-deploy]
  workflow_run:
    workflows: [Check]
    types: [completed]
    branches: [main]

permissions:
  contents: read

jobs:
  plan:
    if: github.ref == 'refs/heads/main' && (github.event_name != 'workflow_run' || github.event.workflow_run.conclusion == 'success')
    runs-on: @RUNNER@
    timeout-minutes: 5
    outputs:
      project: ${{ steps.plan.outputs.project }}
      environment: ${{ steps.plan.outputs.environment }}
      commit: ${{ steps.plan.outputs.commit }}
    steps:
      - id: plan
        name: Read the request
        env:
          PROJECT: ${{ inputs.project || github.event.client_payload.project || 'all' }}
"#;

/// The end of the plan job.
const PLAN_END: &str = r#"          COMMIT: ${{ github.event.client_payload.commit }}
        run: |
          echo "project=$PROJECT" >> "$GITHUB_OUTPUT"
          echo "environment=$ENVIRONMENT" >> "$GITHUB_OUTPUT"
          echo "commit=$COMMIT" >> "$GITHUB_OUTPUT"
"#;

/// The job of one environment, with `@ENVIRONMENT@`, `@NEEDS@`, `@IF@`,
/// `@BEFORE@`, and the steps that put back the results of the check to
/// fill.
const JOB: &str = r#"
  deploy-@ENVIRONMENT@:
    needs: [@NEEDS@]
    if: @IF@
    runs-on: @RUNNER@
    timeout-minutes: 60
    environment:
      name: @ENVIRONMENT@
      deployment: false
    concurrency:
      group: deploy-${{ needs.plan.outputs.project }}-@ENVIRONMENT@
      cancel-in-progress: false
      queue: max
    permissions:
      contents: read
      actions: read
      deployments: write
    outputs:
      deployed: ${{ steps.deploy.outputs.deployed }}
    steps:
      - uses: actions/checkout@v5
        with:
          ref: main
          fetch-depth: 0
          persist-credentials: false
      - name: Install urepo
        run: |
          curl -fsSL https://github.com/2xf-org/urepo/releases/download/v@VERSION@/install.sh | UREPO_VERSION=@VERSION@ sh
          echo "$HOME/.urepo/bin" >> "$GITHUB_PATH"
@PUT_BACK@      - id: deploy
        name: Deploy
        env:
          REQUESTED: ${{ needs.plan.outputs.environment == '@ENVIRONMENT@' }}
          PROJECT: ${{ needs.plan.outputs.project }}
          COMMIT: ${{ needs.plan.outputs.commit }}
          APPROVE: ${{ github.event.client_payload.approve == true && 'yes' || '' }}
          FORCE: ${{ github.event.client_payload.force }}
          BEFORE: @BEFORE@
          GITHUB_TOKEN: ${{ github.token }}
          SECRETS: ${{ toJSON(secrets) }}
        run: |
          while IFS= read -r -d '' name && IFS= read -r -d '' value; do
            export "$name=$value"
          done < <(jq -j 'to_entries[] | select(.key != "github_token") | .key, "\u0000", .value, "\u0000"' <<< "$SECRETS")
          unset SECRETS
          status=0
          if [ "$REQUESTED" = true ]; then
            urepo deploy "$PROJECT@@ENVIRONMENT@" ${COMMIT:+--commit "$COMMIT"} ${APPROVE:+--approve} ${FORCE:+--force "$FORCE"} --json >> deploys.jsonl || status=1
          else
            while IFS=' ' read -r project commit; do
              urepo deploy "$project@@ENVIRONMENT@" --commit "$commit" --json >> deploys.jsonl || status=1
            done < <(jq -r '.[] | "\(.project) \(.commit)"' <<< "${BEFORE:-[]}")
          fi
          jq -s '{deploys: map(.deploys[]), held: map(.held[])}' deploys.jsonl > deploys.json
          jq -r '.deploys[] | "\(.deploy) \(.action) \(.to)"' deploys.json
          jq -r '.held[] | "\(.deploy) \(.state): \(.reason)"' deploys.json >&2
          echo "deployed=$(jq -c '[.deploys[] | select(.action == "deployed") | {project: (.deploy | split("@")[0]), commit: .to}]' deploys.json)" >> "$GITHUB_OUTPUT"
          exit "$status"
"#;

/// The job that ends each deploy that a job of this run left running, such
/// as one that reached its time limit or was cancelled, as `failed`, with
/// `@NEEDS@` to fill. It finds the deploys by the run in their payload.
const FINISH: &str = r#"
  finish:
    needs: [@NEEDS@]
    if: ${{ always() && (contains(needs.*.result, 'failure') || contains(needs.*.result, 'cancelled')) }}
    runs-on: @RUNNER@
    timeout-minutes: 5
    permissions:
      deployments: write
    steps:
      - name: End each deploy that its job left running as failed
        env:
          GITHUB_TOKEN: ${{ github.token }}
          RUN: ${{ github.run_id }}
        run: |
          api() { curl -fsS -H "Authorization: Bearer $GITHUB_TOKEN" -H "Accept: application/vnd.github+json" "$@"; }
          deployments="$GITHUB_API_URL/repos/$GITHUB_REPOSITORY/deployments"
          for id in $(api "$deployments?per_page=100" | jq --arg run "$RUN" '.[] | select((.task | startswith("urepo:")) and .payload.run_id == $run) | .id'); do
            state=$(api "$deployments/$id/statuses?per_page=1" | jq -r '.[0].state // ""')
            if [ "$state" = in_progress ]; then
              api -X POST "$deployments/$id/statuses" -d '{"state": "failure", "description": "its job ended before the deploy did"}' > /dev/null
              echo "deployment $id failed, because its job ended before it"
            fi
          done
"#;

/// The step that puts back the task results that the check job of
/// `@PROJECT@` saved, so a deploy uses the build of the check.
const PUT_BACK: &str = include_str!("put-back.yml");

/// The deploy workflow of a repository with `config`, which deploys the
/// deployed ones of `projects`.
pub(crate) fn file(config: &Config, projects: &[Project]) -> ForgeFile {
    let mut text = String::from(HEAD);
    for environment in &config.environments {
        let _ = writeln!(text, "          - {}", environment.name);
    }
    text.push_str(PLAN);
    let first = config
        .environments
        .first()
        .map_or("", |environment| environment.name.as_str());
    let _ = writeln!(
        text,
        "          ENVIRONMENT: ${{{{ inputs.environment || github.event.client_payload.environment || '{first}' }}}}"
    );
    text.push_str(PLAN_END);
    let put_back: String = projects
        .iter()
        .filter(|project| project.deploy.is_some())
        .map(|project| PUT_BACK.replace("@PROJECT@", &project.name))
        .collect();
    let mut before: Option<&Environment> = None;
    for environment in &config.environments {
        text.push_str(&job(environment, before).replace("@PUT_BACK@", &put_back));
        before = Some(environment);
    }
    let jobs: Vec<String> = config
        .environments
        .iter()
        .map(|environment| format!("deploy-{}", environment.name))
        .collect();
    if !jobs.is_empty() {
        text.push_str(&FINISH.replace("@NEEDS@", &jobs.join(", ")));
    }
    ForgeFile {
        path: ".github/workflows/deploy.yml".to_owned(),
        text: fill(&text, config),
    }
}

/// The job of `environment`, which comes after the job of `before`. It
/// deploys when the run is for it, and, with `auto`, what the job before it
/// deployed.
fn job(environment: &Environment, before: Option<&Environment>) -> String {
    let name = &environment.name;
    let requested = format!("needs.plan.outputs.environment == '{name}'");
    let (needs, condition, deployed) = match before {
        Some(before) if environment.auto => {
            let deployed = format!("needs.deploy-{}.outputs.deployed", before.name);
            (
                format!("plan, deploy-{}", before.name),
                format!(
                    "${{{{ !cancelled() && needs.plan.result == 'success' && ({requested} || ({deployed} != '' && {deployed} != '[]')) }}}}"
                ),
                format!("${{{{ {deployed} }}}}"),
            )
        }
        _ => (
            "plan".to_owned(),
            format!("${{{{ !cancelled() && needs.plan.result == 'success' && {requested} }}}}"),
            "'[]'".to_owned(),
        ),
    };
    JOB.replace("@ENVIRONMENT@", name)
        .replace("@NEEDS@", &needs)
        .replace("@IF@", &condition)
        .replace("@BEFORE@", &deployed)
}
