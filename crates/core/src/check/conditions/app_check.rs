//! The urepo GitHub App check: installed on the repository with permission
//! to open pull requests, write comments, and write deployment records.

use urepo_sys::Sys;

use crate::check::check::{Check, CheckName, Findings};
use crate::check::github::conditions::Conditions;
use crate::check::github::installation::{Installation, RepositoryAccess};

/// The slug of the app when `UREPO_APP` does not name another.
pub(crate) const DEFAULT_APP: &str = "urepo";

/// The slug of the app this caller uses.
fn app_of(sys: &dyn Sys) -> String {
    sys.variable("UREPO_APP")
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| DEFAULT_APP.to_owned())
}

/// Asks GitHub for the installation of the app.
pub(crate) async fn run(sys: &dyn Sys, conditions: &dyn Conditions) -> Check {
    let app = app_of(sys);
    let mut findings = Findings::default();
    match conditions.installation(sys, &app).await {
        Err(why) => findings.not_checked(format!(
            "that the app `{app}` is installed on the repository with its permissions: {why}"
        )),
        Ok(None) => findings.problem(format!(
            "the app `{app}` is not installed on the organization of the repository; set UREPO_APP when the app has another name"
        )),
        Ok(Some(installation)) => judge(&app, &installation, &mut findings),
    }
    findings.into_check(CheckName::UrepoApp)
}

fn judge(app: &str, installation: &Installation, findings: &mut Findings) {
    if installation.access
        == (RepositoryAccess::Selected {
            includes_repository: false,
        })
    {
        findings.problem(format!(
            "the app `{app}` is installed on the organization but not on this repository"
        ));
    }
    if !installation.can_write("pull_requests") {
        findings.problem(format!(
            "the app `{app}` cannot open pull requests: it lacks `pull_requests: write`"
        ));
    }
    if !installation.can_write("issues") && !installation.can_write("pull_requests") {
        findings.problem(format!(
            "the app `{app}` cannot write comments: it lacks `issues: write` or `pull_requests: write`"
        ));
    }
    if !installation.can_write("deployments") {
        findings.problem(format!(
            "the app `{app}` cannot write deployment records: it lacks `deployments: write`"
        ));
    }
}
