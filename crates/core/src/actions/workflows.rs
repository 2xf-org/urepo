//! The two GitHub Actions workflows written into a new workspace by `urepo config init`.

/// How the generated workflows reach the store's bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreCredentials {
    /// Each job assumes an AWS IAM role through GitHub's identity token.
    Roles,
    /// Each job reads a static key from secrets, for a bucket that takes no
    /// roles, such as Cloudflare R2.
    Keys,
}

/// The check workflow: `urepo ci jobs`, a matrix of `urepo ci run`, and `urepo ci result`.
pub(crate) const CHECK_WORKFLOW: &str = include_str!("check.yml");

/// [`CHECK_WORKFLOW`] reaching the store with static keys from secrets.
pub(crate) const CHECK_WORKFLOW_KEYS: &str = include_str!("check_keys.yml");

/// The release workflow: `urepo ci request`, `urepo ci apply --list`, and a matrix
/// of `urepo ci apply`.
pub(crate) const RELEASE_WORKFLOW: &str = include_str!("release.yml");

/// [`RELEASE_WORKFLOW`] reaching the store with static keys from secrets.
pub(crate) const RELEASE_WORKFLOW_KEYS: &str = include_str!("release_keys.yml");

/// Where the check workflow lives, relative to the workspace root.
pub(crate) const CHECK_WORKFLOW_PATH: &str = ".github/workflows/check.yml";

/// The GitHub environment whose secrets hold the trusted key of
/// [`CHECK_WORKFLOW_KEYS`], limited to runs of the main branch.
pub(crate) const TRUSTED_ENVIRONMENT: &str = "urepo-trusted";

/// The empty GitHub environment the check jobs of [`CHECK_WORKFLOW_KEYS`]
/// run in on a pull request.
pub(crate) const PULL_REQUEST_ENVIRONMENT: &str = "urepo-pr";

/// What GitHub needs before `check_workflow` runs, one step each: for a check
/// workflow with store keys, the environments `urepo-trusted` and
/// `urepo-pr`, without which every job fails.
pub(crate) fn github_setup(check_workflow: &str) -> Vec<String> {
    if !check_workflow.contains(TRUSTED_ENVIRONMENT) {
        return Vec::new();
    }
    vec![
        format!(
            "create the GitHub environment `{TRUSTED_ENVIRONMENT}`, limit its deployment branches to the main branch, and give it the secrets UREPO_STORE_TRUSTED_ACCESS_KEY_ID and UREPO_STORE_TRUSTED_SECRET_ACCESS_KEY"
        ),
        format!("create the GitHub environment `{PULL_REQUEST_ENVIRONMENT}`, with no secrets"),
    ]
}

/// Both workflows, each as its path relative to the workspace root and its
/// text: `.github/workflows/check.yml` and `.github/workflows/release.yml`,
/// reaching the store the way `credentials` says. The `github` extension
/// dispatches `release.yml` unless `UREPO_RELEASE_WORKFLOW` names another
/// file.
#[must_use]
pub(crate) const fn workflow_files(
    credentials: StoreCredentials,
) -> [(&'static str, &'static str); 2] {
    let (check, release) = match credentials {
        StoreCredentials::Roles => (CHECK_WORKFLOW, RELEASE_WORKFLOW),
        StoreCredentials::Keys => (CHECK_WORKFLOW_KEYS, RELEASE_WORKFLOW_KEYS),
    };
    [
        (CHECK_WORKFLOW_PATH, check),
        (".github/workflows/release.yml", release),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The step outputs the workflows read are the names the commands write.
    #[test]
    fn the_workflows_read_the_outputs_the_commands_write() {
        for check in [CHECK_WORKFLOW, CHECK_WORKFLOW_KEYS] {
            assert!(check.contains("list: ${{ steps.urepo.outputs.jobs }}"));
        }
        for release in [RELEASE_WORKFLOW, RELEASE_WORKFLOW_KEYS] {
            assert!(release.contains("list: ${{ steps.urepo.outputs.releases }}"));
        }
    }

    /// The workflows with keys assume no role, and give every command that
    /// reaches the store the key.
    #[test]
    fn the_workflows_with_keys_assume_no_role() {
        for (text, commands) in [
            (
                CHECK_WORKFLOW_KEYS,
                ["ci jobs", "ci run", "ci result"].as_slice(),
            ),
            (
                RELEASE_WORKFLOW_KEYS,
                ["ci request", "ci apply --list", "ci apply \""].as_slice(),
            ),
        ] {
            assert!(!text.contains("configure-aws-credentials"));
            assert!(!text.contains("role-to-assume"));
            assert!(!text.contains("id-token"));
            for command in commands {
                let at = text.find(&format!("./urepo {command}")).unwrap();
                let step = &text[text[..at].rfind("- ").unwrap()..at];
                assert!(step.contains("AWS_ACCESS_KEY_ID: ${{"), "{command}");
                assert!(step.contains("AWS_ENDPOINT_URL: ${{ vars.UREPO_STORE_ENDPOINT }}"));
            }
        }
    }

    /// The request job reaches the store, as the checks gate reads
    /// `trusted`, and runs in no GitHub environment, so no deployment
    /// credentials reach it.
    #[test]
    fn a_request_reaches_the_store_without_deployment_credentials() {
        for (text, store) in [
            (
                RELEASE_WORKFLOW,
                "role-to-assume: ${{ vars.UREPO_RELEASE_ROLE }}",
            ),
            (
                RELEASE_WORKFLOW_KEYS,
                "AWS_ACCESS_KEY_ID: ${{ secrets.UREPO_STORE_ACCESS_KEY_ID }}",
            ),
        ] {
            let request = &text[text.find("  request:").unwrap()..text.find("  pending:").unwrap()];
            assert!(request.contains(store));
            assert!(!request.contains("environment:"));
        }
    }

    /// Only runs of the main branch, in the environment `urepo-trusted`, get
    /// the trusted key.
    #[test]
    fn the_trusted_key_comes_from_the_environment_of_main() {
        assert_eq!(
            CHECK_WORKFLOW_KEYS
                .matches("name: ${{ github.event_name == 'pull_request' && 'urepo-pr' || 'urepo-trusted' }}")
                .count(),
            3
        );
        assert!(!RELEASE_WORKFLOW_KEYS.contains("TRUSTED"));
        for name in [TRUSTED_ENVIRONMENT, PULL_REQUEST_ENVIRONMENT] {
            assert!(CHECK_WORKFLOW_KEYS.contains(&format!("'{name}'")));
            assert!(!CHECK_WORKFLOW.contains(name));
        }
        assert_eq!(github_setup(CHECK_WORKFLOW_KEYS).len(), 2);
        assert!(github_setup(CHECK_WORKFLOW).is_empty());
    }
}
