//! The two GitHub Actions workflows written into a new workspace by `urepo config init`.

/// The check workflow: `urepo ci jobs`, a matrix of `urepo ci run`, and `urepo ci result`.
pub(crate) const CHECK_WORKFLOW: &str = include_str!("check.yml");

/// The release workflow: `urepo ci request`, `urepo ci apply --list`, and a matrix
/// of `urepo ci apply`.
pub(crate) const RELEASE_WORKFLOW: &str = include_str!("release.yml");

/// Both workflows, each as its path relative to the workspace root and its
/// text: `.github/workflows/check.yml` and `.github/workflows/release.yml`.
/// The `github` extension dispatches `release.yml` unless
/// `UREPO_RELEASE_WORKFLOW` names another file.
#[must_use]
pub(crate) const fn workflow_files() -> [(&'static str, &'static str); 2] {
    [
        (".github/workflows/check.yml", CHECK_WORKFLOW),
        (".github/workflows/release.yml", RELEASE_WORKFLOW),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The step outputs the workflows read are the names the commands write.
    #[test]
    fn the_workflows_read_the_outputs_the_commands_write() {
        assert!(CHECK_WORKFLOW.contains("list: ${{ steps.urepo.outputs.jobs }}"));
        assert!(RELEASE_WORKFLOW.contains("list: ${{ steps.urepo.outputs.releases }}"));
    }
}
