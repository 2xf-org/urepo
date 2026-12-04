//! The two GitHub Actions workflows, which the extension generates whole
//! from the configuration.
//!
//! Each template marks with a line `# urepo:<name>`, or with the word
//! `urepo:<name>`, each place that the configuration fills: the store step
//! and its permission, the steps and the variables of the repository, the
//! name of the required check, the lists of the dispatch, and the GitHub
//! environment of a release.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use saphyr::{LoadableYamlNode, Yaml};
use thiserror::Error;
use urepo_core::graph::Graph;
use urepo_core::init::FileToWrite;
use urepo_core::model::StoreCredentials;
use urepo_core::release::Scope;
use urepo_sys::Sys;

use crate::github::runs::{NO_OVERRIDE, RELEASE_WORKFLOW, RUN_NAME_EXPRESSION};

/// The check workflow: `urepo ci jobs`, a matrix of `urepo ci run`, and a
/// result.
const CHECK_TEMPLATE: &str = include_str!("check.yml");

/// The release workflow: `urepo ci apply --list` and a matrix of
/// `urepo ci apply`.
const RELEASE_TEMPLATE: &str = include_str!("release.yml");

/// The step that assumes a role.
const STORE_ROLES: &str = include_str!("store_roles.yml");

/// The step that reads a static key from secrets.
const STORE_KEYS: &str = include_str!("store_keys.yml");

/// The folder of both workflows, relative to the workspace root.
const WORKFLOWS: &str = ".github/workflows";

/// The file name of the check workflow.
const CHECK_WORKFLOW: &str = "check.yml";

/// The steps of the repository, relative to the workspace root: a YAML list
/// of GitHub Actions steps.
const STEPS_FILE: &str = ".urepo/github/steps.yml";

/// The variables of the repository, relative to the workspace root: a YAML
/// mapping that becomes the `env` of each workflow.
const ENV_FILE: &str = ".urepo/github/env.yml";

/// The variables of each release job, relative to the workspace root: a YAML
/// mapping that becomes the `env` of the step that applies a release, where
/// the secrets of the release's GitHub environment resolve.
const RELEASE_ENV_FILE: &str = ".urepo/github/release-env.yml";

/// The GitHub environment the check jobs of a push to main run in, whose
/// secrets or role trust give them the key that writes `trusted`.
const MAIN_ENVIRONMENT: &str = "main";

/// The command that writes the workflows again.
pub(crate) const COMMAND: &str = "urepo config workflows";

/// Why the workflows cannot be generated.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum WorkflowError {
    /// The world refused to read a file of the repository.
    #[error("cannot read {}: {source}", path.display())]
    Read {
        /// The file, relative to the workspace root.
        path: PathBuf,
        /// What the world reported.
        source: urepo_sys::Error,
    },
    /// A file of the repository is not the YAML that its place takes.
    #[error("`{}` {reason}", path.display())]
    Yaml {
        /// The file, relative to the workspace root.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// A project that releases has the name that asks for every project.
    #[error(
        "a project with a release table has the name `all`, which a request uses for every project; give the project a different name"
    )]
    ProjectNamedAll,
}

/// What the workflows are generated from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Settings {
    credentials: StoreCredentials,
    /// The display name of the check workflow's `result` job.
    check: Option<String>,
    /// Each urepo environment in chain order, with its GitHub environment
    /// when that has a different name.
    environments: Vec<(String, Option<String>)>,
    /// Each project with a release table, sorted.
    projects: Vec<String>,
    /// The text of [`STEPS_FILE`].
    steps: Option<String>,
    /// The text of [`ENV_FILE`].
    env: Option<String>,
    /// The text of [`RELEASE_ENV_FILE`].
    release_env: Option<String>,
}

/// The workflows of a new workspace, which has no environment yet: the check
/// workflow, reaching the store the way `credentials` says.
pub(crate) fn of_new_workspace(credentials: StoreCredentials) -> Vec<FileToWrite> {
    files(&Settings {
        credentials,
        ..Settings::default()
    })
}

/// The workflows of the workspace of `graph`: the check workflow, and the
/// release workflow when the root file has an environment.
pub(crate) fn of_workspace(
    sys: &dyn Sys,
    graph: &Graph,
) -> Result<Vec<FileToWrite>, WorkflowError> {
    let workspace = graph.workspace();
    let projects: Vec<String> = graph
        .projects()
        .filter(|project| !project.releases.is_empty())
        .map(|project| project.name.to_string())
        .collect();
    if projects.iter().any(|name| name == Scope::ALL) {
        return Err(WorkflowError::ProjectNamedAll);
    }
    let settings = Settings {
        credentials: workspace.store.credentials,
        check: workspace.github.check.clone(),
        environments: workspace
            .environments
            .iter()
            .map(|environment| (environment.name.to_string(), environment.github.clone()))
            .collect(),
        projects,
        steps: read(sys, &workspace.folder, STEPS_FILE, Shape::Sequence)?,
        env: read(sys, &workspace.folder, ENV_FILE, Shape::Mapping)?,
        release_env: read(sys, &workspace.folder, RELEASE_ENV_FILE, Shape::Mapping)?,
    };
    let files = files(&settings);
    for file in &files {
        let text = String::from_utf8_lossy(&file.bytes);
        if let Err(error) = Yaml::load_from_str(&text) {
            return Err(WorkflowError::Yaml {
                path: file.path.clone(),
                reason: format!(
                    "is not YAML with `{STEPS_FILE}`, `{ENV_FILE}` and `{RELEASE_ENV_FILE}` in it: \
                     {error}; write them in block style"
                ),
            });
        }
    }
    Ok(files)
}

/// What GitHub needs before the check workflow writes `trusted`: the
/// environment `main`, limited to the main branch.
pub(crate) fn setup(credentials: StoreCredentials) -> Vec<String> {
    let key = match credentials {
        StoreCredentials::Roles => {
            "trust the role in UREPO_STORE_TRUSTED_ROLE only for this environment"
        }
        StoreCredentials::Keys => {
            "give it the secrets UREPO_STORE_TRUSTED_ACCESS_KEY_ID and UREPO_STORE_TRUSTED_SECRET_ACCESS_KEY"
        }
    };
    vec![format!(
        "create the GitHub environment `{MAIN_ENVIRONMENT}`, limit its deployment branches to the main branch, and {key}"
    )]
}

/// What the top of a file of the repository must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// A list, each item a mapping: the steps.
    Sequence,
    /// A mapping: the variables.
    Mapping,
}

/// The text of the file `path` of the repository, or `None` when the
/// repository has no such file or the file holds no YAML node. urepo does
/// not read what the YAML means: it checks that the text is one document of
/// the shape its place takes.
fn read(
    sys: &dyn Sys,
    root: &Path,
    path: &str,
    shape: Shape,
) -> Result<Option<String>, WorkflowError> {
    let refused = |source| WorkflowError::Read {
        path: PathBuf::from(path),
        source,
    };
    let full = root.join(path);
    if sys.metadata(&full).map_err(refused)?.is_none() {
        return Ok(None);
    }
    let bytes = sys.read(&full).map_err(refused)?;
    let invalid = |reason: String| WorkflowError::Yaml {
        path: PathBuf::from(path),
        reason,
    };
    let text = String::from_utf8(bytes).map_err(|_| invalid("is not UTF-8".to_owned()))?;
    let documents =
        Yaml::load_from_str(&text).map_err(|error| invalid(format!("is not YAML: {error}")))?;
    let fits = match (documents.as_slice(), shape) {
        ([], _) => return Ok(None),
        ([Yaml::Sequence(steps)], Shape::Sequence) => {
            steps.iter().all(|step| matches!(step, Yaml::Mapping(_)))
        }
        ([Yaml::Mapping(_)], Shape::Mapping) => true,
        _ => false,
    };
    if fits {
        Ok(Some(text))
    } else {
        Err(invalid(match shape {
            Shape::Sequence => "is not one YAML list of steps".to_owned(),
            Shape::Mapping => "is not one YAML mapping of variables".to_owned(),
        }))
    }
}

/// The check workflow, and the release workflow when `settings` has an
/// environment, each with its path relative to the workspace root. The check
/// workflow is first.
fn files(settings: &Settings) -> Vec<FileToWrite> {
    let mut files = vec![(CHECK_WORKFLOW, fill(CHECK_TEMPLATE, settings))];
    if !settings.environments.is_empty() {
        files.push((RELEASE_WORKFLOW, fill(RELEASE_TEMPLATE, settings)));
    }
    files
        .into_iter()
        .map(|(name, text)| FileToWrite {
            path: Path::new(WORKFLOWS).join(name),
            bytes: text.into_bytes(),
        })
        .collect()
}

/// `template` with each mark replaced by what `settings` gives it.
fn fill(template: &str, settings: &Settings) -> String {
    let (store, permission) = match settings.credentials {
        StoreCredentials::Roles => (STORE_ROLES, "      id-token: write\n"),
        StoreCredentials::Keys => (STORE_KEYS, ""),
    };
    let steps = settings
        .steps
        .as_deref()
        .map_or_else(String::new, |steps| indented(steps, 6));
    let env = settings
        .env
        .as_deref()
        .map_or_else(String::new, |env| format!("env:\n{}\n", indented(env, 2)));
    let release_env = settings
        .release_env
        .as_deref()
        .map_or_else(String::new, |env| indented(env, 10));
    let check = settings
        .check
        .as_deref()
        .map_or_else(String::new, |name| format!("    name: \"{name}\"\n"));
    template
        .replace("      # urepo:store-credentials\n", store)
        .replace("      # urepo:store-permissions\n", permission)
        .replace("      # urepo:steps\n", &steps)
        .replace("# urepo:env\n", &env)
        .replace("          # urepo:release-env\n", &release_env)
        .replace("    # urepo:check-name\n", &check)
        .replace("      # urepo:inputs\n", &inputs(settings))
        .replace("urepo:run-name", RUN_NAME_EXPRESSION)
        .replace("urepo:environment-name", &environment_name(settings))
}

/// `text` with each line that is not blank moved right by `width` spaces,
/// and one line break at its end.
fn indented(text: &str, width: usize) -> String {
    let mut moved = String::new();
    for line in text.trim_end().lines() {
        if !line.trim().is_empty() {
            moved.push_str(&" ".repeat(width));
            moved.push_str(line.trim_end());
        }
        moved.push('\n');
    }
    moved
}

/// The inputs of the dispatch. GitHub takes the options of a list only as
/// literal text, so a change to the projects or the environments needs the
/// workflow written again.
fn inputs(settings: &Settings) -> String {
    let options = |values: &mut dyn Iterator<Item = &str>| {
        let mut text = String::new();
        for value in values {
            let _ = writeln!(text, "          - \"{value}\"");
        }
        text
    };
    let projects = options(
        &mut [Scope::ALL]
            .into_iter()
            .chain(settings.projects.iter().map(String::as_str)),
    );
    let environments = options(&mut settings.environments.iter().map(|(name, _)| name.as_str()));
    format!(
        "      project:
        description: The project to release. `{all}` releases every project that is behind
        required: true
        type: choice
        options:
{projects}      environment:
        description: The environment to release it to
        required: true
        type: choice
        options:
{environments}      commit:
        description: The commit to release. Empty takes the commit live in the preceding environment
        required: false
        type: string
      override:
        description: The gate to waive
        required: true
        type: choice
        default: \"{NO_OVERRIDE}\"
        options:
          - \"{NO_OVERRIDE}\"
          - \"after\"
      reason:
        description: Why the gate is waived. Required with `after`
        required: false
        type: string
",
        all = Scope::ALL,
    )
}

/// The expression that names the GitHub environment of a release job: the
/// name of the urepo environment, unless the root file gives it another.
fn environment_name(settings: &Settings) -> String {
    let renamed: serde_json::Map<String, serde_json::Value> = settings
        .environments
        .iter()
        .filter_map(|(name, github)| Some((name.clone(), github.clone()?.into())))
        .collect();
    if renamed.is_empty() {
        "${{ matrix.release.env }}".to_owned()
    } else {
        format!(
            "${{{{ fromJSON('{}')[matrix.release.env] || matrix.release.env }}}}",
            serde_json::Value::Object(renamed)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEPS: &str = "- name: Log in\n  run: |\n    echo one\n\n    echo two\n- uses: docker/setup-buildx-action@8d2750c68a42422c14e847fe6c8ac0403b4cbd6f\n";
    const ENV: &str = "# no incremental builds\nCARGO_INCREMENTAL: \"0\"\n";

    fn settings(credentials: StoreCredentials) -> Settings {
        Settings {
            credentials,
            check: None,
            environments: vec![("dev".to_owned(), None), ("prod".to_owned(), None)],
            projects: vec!["hub/api".to_owned(), "web".to_owned()],
            steps: None,
            env: None,
            release_env: None,
        }
    }

    fn texts(settings: &Settings) -> Vec<String> {
        files(settings)
            .into_iter()
            .map(|file| String::from_utf8(file.bytes).expect("a workflow is text"))
            .collect()
    }

    fn every_workflow() -> Vec<(StoreCredentials, String)> {
        [StoreCredentials::Roles, StoreCredentials::Keys]
            .into_iter()
            .flat_map(|credentials| {
                let full = Settings {
                    check: Some("CI Ready".to_owned()),
                    environments: vec![
                        ("dev".to_owned(), None),
                        ("prod".to_owned(), Some("aws-prod".to_owned())),
                    ],
                    steps: Some(STEPS.to_owned()),
                    env: Some(ENV.to_owned()),
                    ..settings(credentials)
                };
                texts(&settings(credentials))
                    .into_iter()
                    .chain(texts(&full))
                    .map(move |text| (credentials, text))
            })
            .collect()
    }

    /// The jobs of `text`, each from its name to the line before the next.
    fn jobs(text: &str) -> Vec<String> {
        let (_, jobs) = text.split_once("\njobs:\n").expect("a jobs table");
        let mut each: Vec<String> = Vec::new();
        for line in jobs.lines() {
            if line.starts_with("  ") && !line.starts_with("   ") {
                each.push(String::new());
            }
            if let Some(job) = each.last_mut() {
                job.push_str(line);
                job.push('\n');
            }
        }
        each
    }

    /// Every mark is filled, every workflow is YAML, and every job that runs
    /// urepo reaches the store.
    #[test]
    fn every_job_that_runs_urepo_gets_the_store_step() {
        for (credentials, text) in every_workflow() {
            assert!(!text.contains("urepo:"), "{text}");
            Yaml::load_from_str(&text).expect("a workflow is YAML");
            let steps = match credentials {
                StoreCredentials::Roles => text.matches("configure-aws-credentials@").count(),
                StoreCredentials::Keys => text.matches("} >> \"$GITHUB_ENV\"").count(),
            };
            assert_eq!(steps, 2, "{credentials:?}");
            assert_eq!(
                text.matches("id-token: write").count(),
                if credentials == StoreCredentials::Roles {
                    2
                } else {
                    0
                }
            );
        }
    }

    /// Every job that runs urepo installs the version the workspace pins with
    /// that release's own installer, the PowerShell one on a Windows runner,
    /// and calls it as `urepo`; none installs whatever release is latest.
    #[test]
    fn every_job_that_runs_urepo_installs_the_pinned_release() {
        const SH: &str = "curl -fsSL \"https://github.com/2xf-org/urepo/releases/download/v$version/install.sh\" | UREPO_VERSION=\"$version\" sh";
        const PWSH: &str = "irm \"https://github.com/2xf-org/urepo/releases/download/v$env:UREPO_VERSION/install.ps1\" | iex";
        for (_, text) in every_workflow() {
            let jobs = jobs(&text);
            let running: Vec<&String> = jobs
                .iter()
                .filter(|job| job.contains("run: urepo ") || job.contains("run: exec urepo "))
                .collect();
            assert_eq!(running.len(), 2, "{text}");
            for job in running {
                assert!(job.contains(SH), "{job}");
                if job.contains("runs-on: ${{ matrix.") {
                    assert!(job.contains(PWSH), "{job}");
                }
            }
            assert!(!text.contains("./urepo"), "{text}");
            assert!(!text.contains("latest/download"), "{text}");
            assert!(!text.contains("urepo install"), "{text}");
        }
    }

    /// The step outputs the workflows read are the names the commands write.
    #[test]
    fn the_workflows_read_the_outputs_the_commands_write() {
        let texts = texts(&settings(StoreCredentials::Keys));
        assert!(texts[0].contains("jobs: ${{ steps.urepo.outputs.jobs }}"));
        assert!(texts[1].contains("releases: ${{ steps.urepo.outputs.releases }}"));
    }

    /// Every third-party action is pinned by its commit.
    #[test]
    fn every_action_is_pinned_by_commit() {
        for (_, text) in every_workflow() {
            for line in text.lines().filter(|line| line.contains("uses: ")) {
                let (_, reference) = line.split_once('@').expect("an action names a version");
                let commit = reference.split_whitespace().next().unwrap_or_default();
                assert_eq!(commit.len(), 40, "{line}");
                assert!(commit.chars().all(|c| c.is_ascii_hexdigit()), "{line}");
            }
        }
    }

    /// Only a push to main runs in `main`; a pull request runs in
    /// no GitHub environment.
    #[test]
    fn only_a_push_to_main_runs_in_the_trusted_environment() {
        let texts = texts(&settings(StoreCredentials::Keys));
        assert_eq!(
            texts[0]
                .matches("name: ${{ github.event_name == 'push' && 'main' || '' }}")
                .count(),
            2
        );
        assert!(!texts[1].contains("'main'"));
        for credentials in [StoreCredentials::Roles, StoreCredentials::Keys] {
            let setup = setup(credentials);
            assert_eq!(setup.len(), 1);
            assert!(setup[0].contains(MAIN_ENVIRONMENT));
        }
    }

    #[test]
    fn each_file_starts_with_the_command_that_writes_it() {
        for (_, text) in every_workflow() {
            let header: Vec<&str> = text.lines().take(2).collect();
            assert!(header[0].contains("Do not edit it"), "{text}");
            assert!(header[1].contains(COMMAND), "{text}");
        }
    }

    #[test]
    fn a_workspace_without_an_environment_gets_only_the_check_workflow() {
        let files = of_new_workspace(StoreCredentials::Roles);
        let paths: Vec<&Path> = files.iter().map(|file| file.path.as_path()).collect();
        assert_eq!(paths, [Path::new(".github/workflows/check.yml")]);
    }

    #[test]
    fn the_dispatch_lists_all_then_the_projects_and_the_chain() {
        let texts = texts(&settings(StoreCredentials::Roles));
        let release = &texts[1];
        let position = |needle: &str| {
            release
                .find(needle)
                .unwrap_or_else(|| panic!("{needle} in {release}"))
        };
        let order = [
            "- \"all\"\n          - \"hub/api\"\n          - \"web\"\n",
            "- \"dev\"\n          - \"prod\"\n",
            "- \"none\"\n          - \"after\"\n",
        ];
        let positions: Vec<usize> = order.iter().map(|needle| position(needle)).collect();
        assert!(positions.is_sorted(), "{release}");
        assert_eq!(release.matches("type: choice").count(), 3);
        assert!(release.contains(RUN_NAME_EXPRESSION));
    }

    /// The steps of the repository go into each job that runs tasks or a
    /// release, after the store step and before urepo.
    #[test]
    fn the_steps_of_the_repository_go_before_urepo_in_the_run_and_apply_jobs() {
        let with = Settings {
            steps: Some(STEPS.to_owned()),
            env: Some(ENV.to_owned()),
            ..settings(StoreCredentials::Keys)
        };
        for text in texts(&with) {
            assert!(
                text.contains(
                    "\nenv:\n  # no incremental builds\n  CARGO_INCREMENTAL: \"0\"\n\npermissions:"
                ),
                "{text}"
            );
            let holding: Vec<String> = jobs(&text)
                .into_iter()
                .filter(|job| job.contains("- name: Log in"))
                .collect();
            assert_eq!(holding.len(), 1, "{text}");
            let job = &holding[0];
            assert!(
                job.contains("      - name: Log in\n        run: |\n          echo one\n\n          echo two\n      - uses: docker/setup-buildx-action@"),
                "{job}"
            );
            let position = |needle: &str| job.find(needle).expect(needle);
            assert!(position("} >> \"$GITHUB_ENV\"") < position("- name: Log in"));
            let urepo = job
                .find("run: exec urepo ci run")
                .or(job.find("run: exec urepo ci apply"));
            assert!(position("- name: Log in") < urepo.expect("the job runs urepo"));
        }
    }

    #[test]
    fn the_check_name_and_the_github_environments_come_from_the_settings() {
        let plain = texts(&settings(StoreCredentials::Roles));
        assert!(plain[0].contains("  result:\n    needs: [plan, run]"));
        assert!(plain[1].contains("      name: ${{ matrix.release.env }}\n"));
        let named = Settings {
            check: Some("CI Ready".to_owned()),
            environments: vec![
                ("dev".to_owned(), None),
                ("prod".to_owned(), Some("aws-prod".to_owned())),
            ],
            ..settings(StoreCredentials::Roles)
        };
        let named = texts(&named);
        assert!(named[0].contains("  result:\n    name: \"CI Ready\"\n    needs: [plan, run]"));
        assert!(named[1].contains(
            "      name: ${{ fromJSON('{\"prod\":\"aws-prod\"}')[matrix.release.env] || matrix.release.env }}\n"
        ));
    }
}
