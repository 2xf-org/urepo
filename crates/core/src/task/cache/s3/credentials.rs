//! The key that signs each request to the bucket, from the variables of
//! the caller.

use std::fmt::{self, Debug};

use urepo_sys::Sys;

/// An AWS access key. It is never printed: its `Debug` form hides every
/// field, and no error or output of urepo holds its values.
#[derive(Clone)]
pub(crate) struct Credentials {
    pub(crate) access_key_id: String,
    pub(crate) secret_access_key: String,
    pub(crate) session_token: Option<String>,
}

impl Credentials {
    /// The key in `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, and
    /// `AWS_SESSION_TOKEN`, or `None` when the caller has none.
    pub(crate) fn from_variables(sys: &dyn Sys) -> Option<Self> {
        let present = |name: &str| sys.variable(name).filter(|value| !value.is_empty());
        Some(Self {
            access_key_id: present("AWS_ACCESS_KEY_ID")?,
            secret_access_key: present("AWS_SECRET_ACCESS_KEY")?,
            session_token: present("AWS_SESSION_TOKEN"),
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
