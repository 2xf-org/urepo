//! Where and as whom urepo talks to GitHub, read from the caller's variables.

use std::fmt::{self, Debug};
use std::sync::OnceLock;

use urepo_core::git::Repository;
use urepo_core::release::ReleaseError;
use urepo_sys::Sys;

/// The address of GitHub's API when `GITHUB_API_URL` is not set.
const PUBLIC_API: &str = "https://api.github.com";

/// The workflow file that `dispatch_release` runs when
/// `UREPO_RELEASE_WORKFLOW` is not set.
const RELEASE_WORKFLOW: &str = "release.yml";

/// A credential. It prints as nothing, so no error, trace or log can carry it.
#[derive(Clone)]
pub(crate) struct Token(String);

impl Token {
    /// The value of the `Authorization` header.
    pub(crate) fn bearer(&self) -> String {
        format!("Bearer {}", self.0)
    }
}

impl Debug for Token {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Token(..)")
    }
}

/// What a call to GitHub needs to know.
#[derive(Clone, Debug)]
pub(crate) struct Settings {
    pub(crate) token: Token,
    /// `owner/name`.
    pub(crate) repository: String,
    /// The API's address without a trailing `/`.
    pub(crate) api: String,
    /// The workflow file that the release workflow lives in.
    pub(crate) release_workflow: String,
}

/// The variables that hold the caller's token, in the order they are read.
const TOKEN_VARIABLES: [&str; 2] = ["GITHUB_TOKEN", "GH_TOKEN"];

impl Settings {
    /// Whether the caller has a token, in `GITHUB_TOKEN` or `GH_TOKEN`.
    pub(crate) fn has_token(sys: &dyn Sys) -> bool {
        TOKEN_VARIABLES.iter().any(|name| {
            sys.variable(name)
                .is_some_and(|value| !value.trim().is_empty())
        })
    }

    /// Reads `GITHUB_TOKEN` or `GH_TOKEN`, `GITHUB_REPOSITORY` or else the
    /// remote `origin` that `git` reports (cached in `origin`), and
    /// `GITHUB_API_URL`.
    ///
    /// # Errors
    ///
    /// [`ReleaseError::Setup`], which exits 2, when the token or the
    /// repository is missing or malformed: the caller's variables are wrong,
    /// and GitHub was not asked.
    pub(crate) async fn read(
        sys: &dyn Sys,
        repository: &Repository,
        origin: &OnceLock<String>,
    ) -> Result<Self, ReleaseError> {
        let variable = |name: &str| sys.variable(name).filter(|value| !value.trim().is_empty());
        let refuse = |reason: &str| ReleaseError::Setup {
            reason: format!("github: {reason}"),
        };
        let token = TOKEN_VARIABLES
            .iter()
            .find_map(|name| variable(name))
            .ok_or_else(|| refuse("no token: set GITHUB_TOKEN or GH_TOKEN"))?;
        let repository = if let Some(repository) = variable("GITHUB_REPOSITORY") {
            repository
        } else {
            let remote = match origin.get() {
                Some(cached) => cached.clone(),
                None => {
                    let remote = repository.origin(sys).await.map_err(|error| {
                        refuse(&format!(
                            "no repository: set GITHUB_REPOSITORY, or give the clone a remote origin \
                             ({error})"
                        ))
                    })?;
                    let _ = origin.set(remote.clone());
                    remote
                }
            };
            from_remote(&remote).ok_or_else(|| {
                refuse("the remote origin does not name a GitHub repository as owner/name")
            })?
        };
        if !is_repository(&repository) {
            return Err(refuse(&format!(
                "the repository `{repository}` is not written owner/name"
            )));
        }
        let api = variable("GITHUB_API_URL").unwrap_or_else(|| PUBLIC_API.to_owned());
        Ok(Self {
            token: Token(token.trim().to_owned()),
            repository,
            api: api.trim_end_matches('/').to_owned(),
            release_workflow: variable("UREPO_RELEASE_WORKFLOW")
                .unwrap_or_else(|| RELEASE_WORKFLOW.to_owned()),
        })
    }
}

/// `owner/name` out of the address of a remote: an `https://` or `ssh://`
/// address, or the `git@host:owner/name` form. Credentials in the address
/// are dropped, never kept.
fn from_remote(remote: &str) -> Option<String> {
    let trimmed = remote.trim().trim_end_matches('/');
    let trimmed = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    let path = if let Some((_, rest)) = trimmed.split_once("://") {
        let (_, path) = rest.split_once('/')?;
        path
    } else {
        let (_, path) = trimmed.split_once(':')?;
        path
    };
    is_repository(path).then(|| path.to_owned())
}

/// Whether `text` is `owner/name` with the characters GitHub allows.
fn is_repository(text: &str) -> bool {
    let allowed = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    text.split_once('/')
        .is_some_and(|(owner, name)| allowed(owner) && allowed(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_of_a_remote_names_the_repository() {
        for remote in [
            "git@github.com:2xf-org/urepo.git",
            "https://github.com/2xf-org/urepo",
            "https://github.com/2xf-org/urepo.git/",
            "ssh://git@github.com/2xf-org/urepo.git",
            "https://x-access-token:secret@github.com/2xf-org/urepo.git",
        ] {
            assert_eq!(
                from_remote(remote).as_deref(),
                Some("2xf-org/urepo"),
                "{remote}"
            );
        }
    }

    #[test]
    fn a_remote_that_is_no_repository_is_refused() {
        assert_eq!(from_remote("/srv/git/project"), None);
        assert_eq!(from_remote("project"), None);
    }

    #[test]
    fn a_token_prints_as_nothing() {
        let token = Token("ghs_secret".to_owned());
        assert!(!format!("{token:?}").contains("secret"));
    }
}
