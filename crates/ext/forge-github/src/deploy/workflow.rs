//! The deploy workflow.
//!
//! It has one job for each environment, in their order, and each job runs in
//! the GitHub environment of the same name. The deploy step gets only the
//! secrets that the deploys name, so it gets only the secrets of that
//! environment that a deploy reads. After a check of `main` passes, the job
//! of the first environment deploys every project that changed. The job of
//! a later environment with `auto` runs after the job before it, in the same
//! run, and deploys what that job made live. A request from a person, from
//! the form or from `urepo deploy`, is a run of its own, and only the job of
//! its environment, and the automatic jobs after it, deploy in it. No job
//! asks for another run, and no job can write the contents of the
//! repository.
//!
//! Each job puts back the task results that the check saved for each project
//! that it deploys, so a deploy uses the build of the check. The jobs of one
//! environment wait in the queue of its concurrency group, so two deploys of
//! one project to one environment never run together, and a request that
//! waits is never cancelled by a newer one. Each job uploads the deploys
//! that it wrote as an artifact of its run, which is the record that urepo
//! trusts. A job that reaches its time limit, or is cancelled, uploads
//! nothing for the deploy that it did not end: the job `finish` writes that
//! deploy as `failed`.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use urepo_api::{Config, Environment, ExtensionError, ForgeFile, Project};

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
    if: github.ref == 'refs/heads/main' && (github.event_name != 'workflow_run' || (github.event.workflow_run.conclusion == 'success' && github.event.workflow_run.event == 'push' && github.event.workflow_run.head_repository.full_name == github.repository))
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
/// `@BEFORE@`, `@ALL@`, the steps that put back the results of the check,
/// and the secrets of the deploys to fill.
const JOB: &str = r#"
  deploy-@ENVIRONMENT@:
    needs: [@NEEDS@]
    if: @IF@
    runs-on: @RUNNER@
    timeout-minutes: 60
    environment: @ENVIRONMENT@
    concurrency:
      group: deploy-@ENVIRONMENT@
      cancel-in-progress: false
      queue: max
    permissions:
      contents: read
      actions: read
      deployments: write
@PACKAGES@    outputs:
      deployed: ${{ steps.deploy.outputs.deployed }}
    steps:
      - uses: actions/checkout@fbc6f3992d24b796d5a048ff273f7fcc4a7b6c09 # v5.1.0
        with:
          ref: main
          fetch-depth: 0
          persist-credentials: false
      - name: Install urepo
        run: |
          curl -fsSL https://github.com/2xf-org/urepo/releases/download/v@VERSION@/install.sh | UREPO_VERSION=@VERSION@ sh
          echo "$HOME/.urepo/bin" >> "$GITHUB_PATH"
      - id: projects
        name: List the projects of this job
        env:
          REQUESTED: ${{ needs.plan.outputs.environment == '@ENVIRONMENT@' }}
          PROJECT: ${{ needs.plan.outputs.project }}
          BEFORE: @BEFORE@
        run: |
          if [ "$REQUESTED" = true ] && [ "$PROJECT" != all ]; then
            list="$PROJECT"
          elif [ "$REQUESTED" = true ]; then
            list="@ALL@"
          else
            list=$(jq -r '[.[].project] | join(" ")' <<< "${BEFORE:-[]}")
          fi
          echo "list= $list " >> "$GITHUB_OUTPUT"
@PUT_BACK@      - id: deploy
        name: Deploy
        env:
          REQUESTED: ${{ needs.plan.outputs.environment == '@ENVIRONMENT@' }}
          PROJECT: ${{ needs.plan.outputs.project }}
          COMMIT: ${{ needs.plan.outputs.commit }}
          APPROVE: ${{ github.event.client_payload.approve == true && 'yes' || '' }}
          FORCE: ${{ github.event.client_payload.force }}
          BEFORE: @BEFORE@
          UREPO_DEPLOYS: ${{ runner.temp }}/urepo-deploys
          GITHUB_TOKEN: ${{ github.token }}
@SECRETS@        run: |
          status=0
          : > deploys.jsonl
          if [ "$REQUESTED" = true ]; then
            urepo deploy "$PROJECT@@ENVIRONMENT@" ${COMMIT:+--commit "$COMMIT"} ${APPROVE:+--approve} ${FORCE:+--force "$FORCE"} --json >> deploys.jsonl || status=1
          else
            while IFS=' ' read -r project commit; do
              urepo deploy "$project@@ENVIRONMENT@" --commit "$commit" --json >> deploys.jsonl || status=1
            done < <(jq -r '.[] | "\(.project) \(.commit)"' <<< "${BEFORE:-[]}")
          fi
          jq -s '{deploys: map(if has("deploys") then .deploys[] elif has("state") then . else empty end), held: map(.held[]?), errors: map(select(has("error")))}' deploys.jsonl > deploys.json
          jq -r '.deploys[] | "\(.deploy) \(.state) \(.to)"' deploys.json
          jq -r '.held[] | "\(.deploy) \(.state): \(.reason)"' deploys.json >&2
          jq -r '.errors[] | "\(.error)\n  fix: \(.fix)"' deploys.json >&2
          echo "deployed=$(jq -c '[.deploys[] | select(.state == "deployed") | {project: (.deploy | split("@")[0]), commit: .to}]' deploys.json)" >> "$GITHUB_OUTPUT"
          exit "$status"
      - uses: actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02 # v4.6.2
        if: always()
        with:
          name: urepo-deploys-@ENVIRONMENT@-${{ github.run_attempt }}
          path: ${{ runner.temp }}/urepo-deploys
          if-no-files-found: ignore
          retention-days: 90
"#;

/// The job that writes each deploy that a job of this run left running,
/// such as one that reached its time limit or was cancelled, as `failed`,
/// with `@NEEDS@` to fill. It finds the deploys by the run in the payload of
/// their deployments, and uploads them as an artifact of its run.
const FINISH: &str = r#"
  finish:
    needs: [@NEEDS@]
    if: ${{ always() && (contains(needs.*.result, 'failure') || contains(needs.*.result, 'cancelled')) }}
    runs-on: @RUNNER@
    timeout-minutes: 5
    permissions:
      actions: read
      deployments: write
    steps:
      - name: Write each deploy that its job left running as failed
        env:
          GITHUB_TOKEN: ${{ github.token }}
          RUN: ${{ github.run_id }}
          FOLDER: ${{ runner.temp }}/urepo-deploys
        run: |
          api() { curl -fsS -H "Authorization: Bearer $GITHUB_TOKEN" -H "Accept: application/vnd.github+json" "$@"; }
          deployments="$GITHUB_API_URL/repos/$GITHUB_REPOSITORY/deployments"
          mkdir -p "$FOLDER"
          api "$deployments?per_page=100" | jq -c --arg run "$RUN" '.[] | select((.task | startswith("urepo:")) and .payload.run_id == $run and (.payload.build | type) == "string")' | while IFS= read -r deployment; do
            id=$(jq -r .id <<< "$deployment")
            state=$(api "$deployments/$id/statuses?per_page=1" | jq -r '.[0].state // ""')
            if [ "$state" = in_progress ]; then
              api -X POST "$deployments/$id/statuses" -d '{"state": "failure", "description": "its job ended before the deploy did"}' > /dev/null
              jq '{id: (.id | tostring), environment: .environment, build: {project: (.task | ltrimstr("urepo:")), commit: .sha, digest: .payload.build, keep: (.payload.keep // []), image: .payload.image}, state: "failed", by: .payload.by, force: .payload.force}' <<< "$deployment" > "$FOLDER/$id.json"
              echo "deployment $id failed, because its job ended before it"
            fi
          done
      - uses: actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02 # v4.6.2
        with:
          name: urepo-deploys-finish-${{ github.run_attempt }}
          path: ${{ runner.temp }}/urepo-deploys
          if-no-files-found: ignore
          retention-days: 90
"#;

/// The step that puts back the task results that the check job of
/// `@PROJECT@` saved, so a deploy uses the build of the check.
const PUT_BACK: &str = include_str!("put-back.yml");

/// The deploy workflow of a repository with `config`, which deploys the
/// deployed ones of `projects`. The file names at least one environment.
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
    let deployed: Vec<&Project> = projects
        .iter()
        .filter(|project| project.deploy.is_some())
        .collect();
    let put_back: String = deployed
        .iter()
        .map(|project| PUT_BACK.replace("@PROJECT@", &project.name))
        .collect();
    let all: Vec<&str> = deployed
        .iter()
        .map(|project| project.name.as_str())
        .collect();
    let secrets: String = secrets(config, &deployed)
        .iter()
        .map(|name| format!("          {name}: ${{{{ secrets.{name} }}}}\n"))
        .collect();
    let mut before: Option<&Environment> = None;
    for environment in &config.environments {
        text.push_str(
            &job(environment, before)
                .replace("@PUT_BACK@", &put_back)
                .replace("@ALL@", &all.join(" "))
                .replace("@SECRETS@", &secrets),
        );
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

/// Refuses a secret of a deploy whose name starts with `GITHUB_`: GitHub
/// keeps those names for itself, and a deploy never gets the token of the
/// forge.
///
/// # Errors
///
/// When a deploy of `projects` names such a secret.
pub(crate) fn check_secrets(config: &Config, projects: &[Project]) -> Result<(), ExtensionError> {
    let deployed: Vec<&Project> = projects
        .iter()
        .filter(|project| project.deploy.is_some())
        .collect();
    match secrets(config, &deployed)
        .into_iter()
        .find(|name| name.to_ascii_uppercase().starts_with("GITHUB_"))
    {
        Some(name) => Err(ExtensionError::new(format!(
            "a deploy names the secret {name}, and GitHub keeps each name that starts with GITHUB_ for itself\n  fix: give the secret a name that does not start with GITHUB_"
        ))),
        None => Ok(()),
    }
}

/// The names of the secrets that the deploys of `deployed` read, in order:
/// `secrets` of `[project.<name>.deploy]`, and of `[deploy.<name>]` that a
/// project uses.
fn secrets(config: &Config, deployed: &[&Project]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for deploy in deployed
        .iter()
        .filter_map(|project| project.deploy.as_ref())
    {
        names.extend(deploy.commands.secrets.iter().cloned());
        if let Some(commands) = deploy
            .extension
            .as_ref()
            .and_then(|extension| config.deploys.get(extension))
        {
            names.extend(commands.secrets.iter().cloned());
        }
    }
    names
}
/// The job of `environment`, which comes after the job of `before`. It
/// deploys when the run is for it, and, with `auto`, what the job before it
/// deployed. Only the job of the first environment makes builds, so only it
/// can push an image to the registry of GitHub.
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
    let packages = if before.is_none() {
        "      packages: write\n"
    } else {
        ""
    };
    JOB.replace("@ENVIRONMENT@", name)
        .replace("@PACKAGES@", packages)
        .replace("@NEEDS@", &needs)
        .replace("@IF@", &condition)
        .replace("@BEFORE@", &deployed)
}
