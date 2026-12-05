//! Who asks for a deploy: the login of `gh` on a laptop, and the actors of
//! the run in a job of GitHub Actions.

use std::path::Path;

use serde::Deserialize;
use urepo_api::{ExtensionError, Person};
use urepo_sys::{Command, Input, Output, Sys, Variables};

use crate::settings::{TOKEN_VARIABLES, TOOL_VARIABLES};

/// The user of `gh api user`, as far as urepo reads it.
#[derive(Deserialize)]
struct User {
    login: String,
}

/// The person who asks. In a job, `GITHUB_ACTOR` is the person who started
/// the run, and `GITHUB_TRIGGERING_ACTOR` the person who started it again.
/// On a laptop, it is the user of `gh api user`, with the token that urepo
/// uses.
pub(crate) async fn read(sys: &dyn Sys, root: &Path) -> Result<Person, ExtensionError> {
    let variable = |name: &str| sys.variable(name).filter(|value| !value.trim().is_empty());
    if variable("GITHUB_ACTIONS").as_deref() == Some("true") {
        let login = variable("GITHUB_ACTOR").ok_or_else(|| {
            ExtensionError::new(
                "the job does not say who started it, because GITHUB_ACTOR is not set\n  fix: run urepo deploy in a job of GitHub Actions, which sets GITHUB_ACTOR",
            )
        })?;
        let again = variable("GITHUB_TRIGGERING_ACTOR").filter(|again| *again != login);
        return Ok(Person { login, again });
    }
    let mut variables = Variables::only(sys, &TOOL_VARIABLES);
    if let Some(token) = TOKEN_VARIABLES.iter().find_map(|name| variable(name)) {
        variables = variables.with("GH_TOKEN", token);
    }
    let command = Command {
        program: "gh".to_owned(),
        arguments: vec!["api".to_owned(), "user".to_owned()],
        folder: root.to_path_buf(),
        variables: variables.into(),
        input: Input::Closed,
        output: Output::Captured,
    };
    let unknown = || {
        ExtensionError::new(
            "urepo cannot tell who you are on GitHub, because gh api user did not answer\n  fix: gh auth login",
        )
    };
    let mut process = sys.spawn(command).map_err(|_| unknown())?;
    let finished = process.finish().await.map_err(|_| unknown())?;
    if !finished.exit.success() {
        return Err(unknown());
    }
    let user: User = serde_json::from_slice(&finished.stdout()).map_err(|_| unknown())?;
    if user.login.is_empty() {
        return Err(unknown());
    }
    Ok(Person {
        login: user.login,
        again: None,
    })
}
