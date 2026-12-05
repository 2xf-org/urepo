//! Where and as whom urepo talks to GitHub.

use std::fmt::{self, Debug};
use std::path::Path;

use urepo_api::ExtensionError;
use urepo_sys::{Command, Input, Output, Sys, Variables};

/// The variables that hold a GitHub token.
pub(crate) const TOKEN_VARIABLES: [&str; 2] = ["GITHUB_TOKEN", "GH_TOKEN"];

/// The variables that `gh` and `git` need to find their configuration.
pub(crate) const TOOL_VARIABLES: [&str; 6] = [
    "PATH",
    "HOME",
    "USERPROFILE",
    "XDG_CONFIG_HOME",
    "GH_CONFIG_DIR",
    "GIT_CONFIG_GLOBAL",
];

/// The address of the API when `GITHUB_API_URL` is not set.
const PUBLIC_API: &str = "https://api.github.com";

/// A credential. It prints as nothing, so no error or trace carries it.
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

/// What a call to GitHub needs.
#[derive(Clone, Debug)]
pub(crate) struct Settings {
    /// The token.
    pub(crate) token: Token,
    /// `owner/name`.
    pub(crate) repository: String,
    /// The address of the API, without a trailing `/`.
    pub(crate) api: String,
}

impl Settings {
    /// Reads the settings for the repository at `root`.
    ///
    /// # Errors
    ///
    /// When no token and no repository can be found.
    pub(crate) async fn read(sys: &dyn Sys, root: &Path) -> Result<Self, ExtensionError> {
        let variable = |name: &str| sys.variable(name).filter(|value| !value.trim().is_empty());
        let token = match TOKEN_VARIABLES.iter().find_map(|name| variable(name)) {
            Some(token) => token,
            None => output(sys, root, "gh", &["auth", "token"])
                .await
                .ok_or_else(|| {
                    ExtensionError::new(
                        "GitHub needs a token\n  fix: gh auth login, or set GITHUB_TOKEN",
                    )
                })?,
        };
        let repository = match variable("GITHUB_REPOSITORY") {
            Some(repository) => repository,
            None => output(sys, root, "git", &["remote", "get-url", "origin"])
                .await
                .and_then(|remote| from_remote(&remote))
                .ok_or_else(|| {
                    ExtensionError::new(
                        "the remote origin names no GitHub repository\n  fix: git remote add origin https://github.com/<owner>/<name>",
                    )
                })?,
        };
        if !is_repository(&repository) {
            return Err(ExtensionError::new(format!(
                "GITHUB_REPOSITORY is {repository}, and it must be <owner>/<name>\n  fix: set GITHUB_REPOSITORY to <owner>/<name>, or unset it"
            )));
        }
        let api = variable("GITHUB_API_URL").unwrap_or_else(|| PUBLIC_API.to_owned());
        Ok(Self {
            token: Token(token.trim().to_owned()),
            repository,
            api: api.trim_end_matches('/').to_owned(),
        })
    }
}

/// What `program` with `arguments` prints, trimmed, when it succeeds.
pub(crate) async fn output(
    sys: &dyn Sys,
    root: &Path,
    program: &str,
    arguments: &[&str],
) -> Option<String> {
    let command = Command {
        program: program.to_owned(),
        arguments: arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect(),
        folder: root.to_path_buf(),
        variables: Variables::only(sys, &TOOL_VARIABLES).into(),
        input: Input::Closed,
        output: Output::Captured,
    };
    let finished = sys.spawn(command).ok()?.finish().await.ok()?;
    let text = String::from_utf8(finished.stdout()).ok()?;
    let text = text.trim();
    (finished.exit.success() && !text.is_empty()).then(|| text.to_owned())
}

/// `owner/name` from the address of a remote: `https://`, `ssh://`, or
/// `git@host:owner/name`. Credentials in the address are dropped.
pub(crate) fn from_remote(remote: &str) -> Option<String> {
    let trimmed = remote.trim().trim_end_matches('/');
    let trimmed = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    let path = if let Some((_, rest)) = trimmed.split_once("://") {
        rest.split_once('/')?.1
    } else {
        trimmed.split_once(':')?.1
    };
    is_repository(path).then(|| path.to_owned())
}

/// Whether `text` is `owner/name`, with the characters that GitHub allows.
fn is_repository(text: &str) -> bool {
    let allowed = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
            })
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
            "git@github.com:acme/acme.git",
            "https://github.com/acme/acme",
            "https://user:secret@github.com/acme/acme.git/",
            "ssh://git@github.com/acme/acme.git",
        ] {
            assert_eq!(
                from_remote(remote).as_deref(),
                Some("acme/acme"),
                "{remote}"
            );
        }
        assert_eq!(from_remote("https://github.com/acme"), None);
        assert_eq!(from_remote("/srv/git/acme"), None);
    }

    #[test]
    fn a_token_prints_as_nothing() {
        assert_eq!(format!("{:?}", Token("secret".to_owned())), "Token(..)");
    }
}
