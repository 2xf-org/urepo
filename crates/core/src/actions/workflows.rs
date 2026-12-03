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
        (".github/workflows/check.yml", check),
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
                ["ci apply --list", "ci apply \""].as_slice(),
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
    }
}
