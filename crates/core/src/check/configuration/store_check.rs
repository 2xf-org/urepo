//! The remote store: that it answers, and that a laptop is not set to write
//! to it.

use urepo_sys::Sys;

use crate::actions;
use crate::check::check::{Check, CheckName, Findings};
use crate::model::StoreSettings;
use crate::store::{ACCESS_KEY_ID, Credentials, Remote, RemotePrefix, SECRET_ACCESS_KEY};

/// The check of the store, or `None` when the workspace has no remote and
/// the caller sets no prefix to write to.
pub(crate) async fn run(sys: &dyn Sys, store: &StoreSettings) -> Option<Check> {
    let write = RemotePrefix::from_caller(sys);
    if store.remote.is_none() && matches!(write, Ok(None)) {
        return None;
    }
    let mut findings = Findings::default();
    match write {
        Err(error) => findings.problem(error.to_string()),
        Ok(Some(prefix)) => {
            let variable = RemotePrefix::VARIABLE;
            if !actions::running(sys) {
                findings.problem(format!(
                    "{variable} names `{prefix}` outside continuous integration; a laptop never writes to the remote store, so unset it"
                ));
            }
            if store.remote.is_none() {
                findings.problem(format!(
                    "{variable} names `{prefix}` and [store] sets no remote"
                ));
            }
        }
        Ok(None) => {}
    }
    if let Some(address) = &store.remote {
        match Remote::turned_off(sys) {
            Err(error) => findings.problem(error.to_string()),
            Ok(true) => findings.note(format!(
                "{} is `off`, so {address} is not asked",
                Remote::VARIABLE
            )),
            Ok(false) => answers(sys, address, &mut findings).await,
        }
    }
    Some(findings.into_check(CheckName::Store))
}

/// Asks the bucket for the first object under `trusted`.
async fn answers(sys: &dyn Sys, address: &str, findings: &mut Findings) {
    let remote = match Remote::from_variables(sys, address) {
        Ok(remote) => remote,
        Err(error) => {
            findings.problem(format!("[store] remote: {error}"));
            return;
        }
    };
    if Credentials::from_variables(sys).is_none() {
        findings.not_checked(format!(
            "that {address} answers: needs {ACCESS_KEY_ID} and {SECRET_ACCESS_KEY} in the caller's variables"
        ));
        return;
    }
    if let Err(error) = remote.answers(RemotePrefix::Trusted).await {
        findings.problem(format!("{address} does not answer: {error}"));
    }
    findings.note(
        "whether the bucket refuses a write to `trusted` is not tested, since the test would write",
    );
}
