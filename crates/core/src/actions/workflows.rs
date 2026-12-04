//! The two GitHub Actions workflows written into a new workspace by `urepo config init`.
//!
//! Both templates mark where each job reaches the store with the line
//! `# urepo:store-credentials` among its steps and `# urepo:store-permissions`
//! among its permissions; [`workflow_files`] fills both from one source, the
//! roles or the static keys.

/// How the generated workflows reach the store's bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreCredentials {
    /// Each job assumes an AWS IAM role through GitHub's identity token.
    Roles,
    /// Each job reads a static key from secrets, for a bucket that takes no
    /// roles, such as Cloudflare R2.
    Keys,
}

/// The check workflow: `urepo ci jobs`, a matrix of `urepo ci run`, and a
/// result.
const CHECK_WORKFLOW: &str = include_str!("check.yml");

/// The release workflow: `urepo ci apply --list` and a matrix of
/// `urepo ci apply`.
const RELEASE_WORKFLOW: &str = include_str!("release.yml");

/// The step that assumes a role.
const STORE_ROLES: &str = include_str!("store_roles.yml");

/// The step that reads a static key from secrets.
const STORE_KEYS: &str = include_str!("store_keys.yml");

/// The line a template holds where a job's store step goes.
const STEP_MARK: &str = "      # urepo:store-credentials\n";

/// The line a template holds where a job's store permission goes.
const PERMISSION_MARK: &str = "      # urepo:store-permissions\n";

/// Where the check workflow lives, relative to the workspace root.
pub(crate) const CHECK_WORKFLOW_PATH: &str = ".github/workflows/check.yml";

/// Where the release workflow lives, relative to the workspace root.
const RELEASE_WORKFLOW_PATH: &str = ".github/workflows/release.yml";

/// The GitHub environment the check jobs of a push to main run in, whose
/// secrets or role trust give them the key that writes `trusted`.
pub(crate) const MAIN_ENVIRONMENT: &str = "main";

/// What GitHub needs before `check_workflow` writes `trusted`: the
/// environment `main`, limited to the main branch, which a check
/// workflow other than urepo's may not name.
pub(crate) fn github_setup(check_workflow: &str) -> Vec<String> {
    if !check_workflow.contains(MAIN_ENVIRONMENT) {
        return Vec::new();
    }
    let key = if check_workflow.contains("role-to-assume") {
        "trust the role in UREPO_STORE_TRUSTED_ROLE only for this environment"
    } else {
        "give it the secrets UREPO_STORE_TRUSTED_ACCESS_KEY_ID and UREPO_STORE_TRUSTED_SECRET_ACCESS_KEY"
    };
    vec![format!(
        "create the GitHub environment `{MAIN_ENVIRONMENT}`, limit its deployment branches to the main branch, and {key}"
    )]
}

/// Both workflows, each as its path relative to the workspace root and its
/// text: `.github/workflows/check.yml` and `.github/workflows/release.yml`,
/// reaching the store the way `credentials` says.
#[must_use]
pub(crate) fn workflow_files(credentials: StoreCredentials) -> [(&'static str, String); 2] {
    [
        (CHECK_WORKFLOW_PATH, fill(CHECK_WORKFLOW, credentials)),
        (RELEASE_WORKFLOW_PATH, fill(RELEASE_WORKFLOW, credentials)),
    ]
}

/// `template` with its marks replaced by the store step and permission of
/// `credentials`.
fn fill(template: &str, credentials: StoreCredentials) -> String {
    let (step, permission) = match credentials {
        StoreCredentials::Roles => (STORE_ROLES, "      id-token: write\n"),
        StoreCredentials::Keys => (STORE_KEYS, ""),
    };
    template
        .replace(STEP_MARK, step)
        .replace(PERMISSION_MARK, permission)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_workflow() -> Vec<(StoreCredentials, String)> {
        [StoreCredentials::Roles, StoreCredentials::Keys]
            .into_iter()
            .flat_map(|credentials| {
                workflow_files(credentials)
                    .into_iter()
                    .map(move |(_, text)| (credentials, text))
            })
            .collect()
    }

    /// Every mark is filled, and every job that runs urepo reaches the store.
    #[test]
    fn every_job_that_runs_urepo_gets_the_store_step() {
        for (credentials, text) in every_workflow() {
            assert!(!text.contains("urepo:"), "{text}");
            let steps = match credentials {
                StoreCredentials::Roles => text.matches("configure-aws-credentials@").count(),
                StoreCredentials::Keys => text.matches(">> \"$GITHUB_ENV\"").count(),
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
            let running: Vec<&String> = each
                .iter()
                .filter(|job| job.contains("run: urepo "))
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
        let [(_, check), (_, release)] = workflow_files(StoreCredentials::Keys);
        assert!(check.contains("runners: ${{ steps.urepo.outputs.runners }}"));
        assert!(release.contains("releases: ${{ steps.urepo.outputs.releases }}"));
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
        let [(_, check), (_, release)] = workflow_files(StoreCredentials::Keys);
        assert_eq!(
            check
                .matches("name: ${{ github.event_name == 'push' && 'main' || '' }}")
                .count(),
            2
        );
        assert!(!release.contains("'main'"));
        for credentials in [StoreCredentials::Roles, StoreCredentials::Keys] {
            let [(_, check), _] = workflow_files(credentials);
            let setup = github_setup(&check);
            assert_eq!(setup.len(), 1);
            assert!(setup[0].contains(MAIN_ENVIRONMENT));
        }
        assert!(github_setup("name: Check\n").is_empty());
    }
}
