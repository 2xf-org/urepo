//! The credentials of the remote store, read from the caller's variables.

use std::fmt::{self, Debug};

use urepo_sys::Sys;

/// The variable that holds the key's identifier.
pub(crate) const ACCESS_KEY_ID: &str = "AWS_ACCESS_KEY_ID";

/// The variable that holds the key's secret.
pub(crate) const SECRET_ACCESS_KEY: &str = "AWS_SECRET_ACCESS_KEY";

/// The variable that holds the session token of a temporary key.
pub(crate) const SESSION_TOKEN: &str = "AWS_SESSION_TOKEN";

/// An AWS access key, which signs each request to the remote store.
///
/// It is never printed: its `Debug` form hides every field, and no error,
/// view or trace of urepo holds its values.
#[derive(Clone)]
pub(crate) struct Credentials {
    pub(crate) access_key_id: String,
    pub(crate) secret_access_key: String,
    pub(crate) session_token: Option<String>,
}

impl Credentials {
    /// The key in `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and, when the
    /// key is temporary, `AWS_SESSION_TOKEN`, or `None` when the caller has no
    /// key.
    pub(crate) fn from_variables(sys: &dyn Sys) -> Option<Self> {
        let present = |name: &str| sys.variable(name).filter(|value| !value.is_empty());
        Some(Self {
            access_key_id: present(ACCESS_KEY_ID)?,
            secret_access_key: present(SECRET_ACCESS_KEY)?,
            session_token: present(SESSION_TOKEN),
        })
    }
}

impl Debug for Credentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Credentials { .. }")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_debug_form_of_credentials_prints_none_of_their_values() {
        let credentials = Credentials {
            access_key_id: "AKIDEXAMPLE".to_owned(),
            secret_access_key: "secret".to_owned(),
            session_token: Some("token".to_owned()),
        };
        let printed = format!("{credentials:?} {credentials:#?}");
        for value in ["AKIDEXAMPLE", "secret", "token"] {
            assert!(!printed.contains(value), "{printed}");
        }
    }
}
