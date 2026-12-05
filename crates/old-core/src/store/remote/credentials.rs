//! The credentials of the remote store, read from the caller's variables.

use std::fmt::{self, Debug};

use urepo_sys::Sys;

/// The variables that hold a key: its identifier, its secret and, for a
/// temporary key, its session token.
struct KeyVariables {
    access_key_id: &'static str,
    secret_access_key: &'static str,
    session_token: &'static str,
}

/// The store's own key, which wins: a release command or a deploy tool that
/// sets the AWS variables for itself never changes the key of the store.
const STORE_KEY: KeyVariables = KeyVariables {
    access_key_id: "UREPO_STORE_ACCESS_KEY_ID",
    secret_access_key: "UREPO_STORE_SECRET_ACCESS_KEY",
    session_token: "UREPO_STORE_SESSION_TOKEN",
};

/// The standard AWS key, such as a role's temporary key, when the store has
/// none of its own.
const AWS_KEY: KeyVariables = KeyVariables {
    access_key_id: "AWS_ACCESS_KEY_ID",
    secret_access_key: "AWS_SECRET_ACCESS_KEY",
    session_token: "AWS_SESSION_TOKEN",
};

/// The variables of the store's own key, which no release command sees.
pub(crate) const STORE_KEY_VARIABLES: [&str; 3] = [
    STORE_KEY.access_key_id,
    STORE_KEY.secret_access_key,
    STORE_KEY.session_token,
];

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
    /// The store's own key in `UREPO_STORE_ACCESS_KEY_ID`,
    /// `UREPO_STORE_SECRET_ACCESS_KEY` and `UREPO_STORE_SESSION_TOKEN`, else
    /// the key in `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and
    /// `AWS_SESSION_TOKEN`, or `None` when the caller has neither.
    pub(crate) fn from_variables(sys: &dyn Sys) -> Option<Self> {
        Self::read(sys, &STORE_KEY).or_else(|| Self::read(sys, &AWS_KEY))
    }

    fn read(sys: &dyn Sys, variables: &KeyVariables) -> Option<Self> {
        let present = |name: &str| sys.variable(name).filter(|value| !value.is_empty());
        Some(Self {
            access_key_id: present(variables.access_key_id)?,
            secret_access_key: present(variables.secret_access_key)?,
            session_token: present(variables.session_token),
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
